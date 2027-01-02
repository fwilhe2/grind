#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# screenshots.sh — the same two documents, photographed in one of grind's shells.
#
#   scripts/screenshots.sh [--desktop] [output-directory]    # default: screenshots/<platform>
#   scripts/screenshots.sh --windows [output-directory]      # the Windows shell's, from Linux
#   scripts/screenshots.sh --web [output-directory]          # the browser version's
#   scripts/screenshots.sh --tui [output-directory]          # the terminal shell's
#   scripts/screenshots.sh --compare    # which of the README's pictures would change; changes none
#   scripts/screenshots.sh --images     # the same, and puts the changed ones in images/
#
# The last two are for Linux. They photograph every shell images/ has a picture of, as `sheet.png` of the
# Linux one and `sheet-web.png`, `-tui`, `-windows` of the others (scripts/screenshots/compare.py), in
# light mode only.
#
# Run it on Linux, Windows (Git Bash or MSYS2) and macOS in turn; each run photographs only the
# shell native to the machine it is on, light and dark. The documents are built through the CLI
# from fixed data — no TODAY(), no RAND(), the document's locale set, the user's grind settings
# kept out — so a picture taken next month differs from today's only where grind changed.
#
#   Linux    grind-sheet-gtk, grind-text-gtk  --render-to on a private Broadway display, so the
#                                             desktop's scale, fonts and accent stay out of it;
#                                             --desktop uses the session's own display instead
#   Windows  grind-win32.exe                  --render-to, BMP converted to PNG; with --windows,
#                                             a real window in scripts/windows-vm.sh's machine
#   macOS    Grind.app                        --drive, a real window with its title bar
#
#   --web    ui_web/dist               `grind serve` behind it, in a headless Firefox
#   --tui    grind-tui                 run in tmux, whose screen that Firefox then draws
#
# Everything photographed is built first, from this checkout as it stands (debug builds; the page in
# ui_web/dist is one afterwards, too). An installed grind is never used. Linux without --desktop
# needs gtk4-broadwayd and firefox; --web and --tui need firefox and node, --tui also tmux; --web what
# ui_web/build.sh asks for, and --windows cargo-xwin and llvm-rc.

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
die() { echo "screenshots: $*" >&2; exit 1; }

case "$(uname -s)" in
    Linux) platform=linux exe= ;;
    Darwin) platform=macos exe= ;;
    MINGW* | MSYS* | CYGWIN*) platform=windows exe=.exe ;;
    *) echo "screenshots: no native shell for $(uname -s)" >&2; exit 1 ;;
esac

if [ "${1:-}" = --compare ] || [ "${1:-}" = --images ]; then
    [ "$platform" = linux ] || die "$1 is for Linux"
    compare="$root/scripts/screenshots/compare.py"
    shells=$(python3 "$compare" shells) || exit 1
    done=()
    for shell in $shells; do
        option=(--light --"$shell")
        [ "$shell" = linux ] && option=(--light)
        if "$0" "${option[@]}" >/dev/null; then
            done+=("$shell")
        else
            echo "screenshots: no pictures of $shell, for the reason above" >&2
        fi
    done
    mode=report
    [ "$1" = --images ] && mode=replace
    exec python3 "$compare" "$mode" "${done[@]}"
fi

# --light is how --compare and --images call this script.
schemes=(light dark)
if [ "${1:-}" = --light ]; then
    schemes=(light)
    shift
fi
desktop=
if [ "${1:-}" = --desktop ]; then
    desktop=1
    shift
elif [ "${1:-}" = --windows ]; then
    [ "$platform" = linux ] || die "--windows is for Linux; on Windows there is nothing to add"
    platform=windows_vm
    shift
elif [ "${1:-}" = --web ] || [ "${1:-}" = --tui ]; then
    [ "$platform" != windows ] || die "$1 is for Linux and macOS"
    platform=${1#--}
    shift
fi
out=${1:-$root/screenshots/${platform%_vm}}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
own_config=${XDG_CONFIG_HOME:-}
pids=()
cleanup() {
    for pid in "${pids[@]+"${pids[@]}"}"; do kill "$pid" 2>/dev/null || true; done
    rm -rf "$work"
}
trap cleanup EXIT

built="${CARGO_TARGET_DIR:-$root/target}"
# From the checkout, whose rust-toolchain.toml then says which Rust.
build() { (cd "$root" && cargo build "$@" >&2) || die "the build failed"; }
case "$platform" in
    linux) build -p grind-cli -p grind-sheet-gtk -p grind-text-gtk ;;
    windows) build -p grind-cli -p grind-win32 ;;
    windows_vm)
        command -v cargo-xwin >/dev/null || die "no cargo-xwin; run: cargo install cargo-xwin"
        command -v llvm-rc >/dev/null ||
            die "no llvm-rc, without which grind has no icon; install the package llvm"
        build -p grind-cli
        win32="$built/x86_64-pc-windows-msvc/debug/grind-win32.exe"
        xwin() {
            (cd "$root" && cargo xwin build -p grind-win32 --target x86_64-pc-windows-msvc >&2) ||
                die "the build failed"
        }
        xwin
        # Built before llvm-rc was there, it is not built again by itself.
        if ! grep -qa Microsoft.Windows.Common-Controls "$win32"; then
            touch "$root/ui_win32/build.rs"
            xwin
        fi
        ;;
    macos) build -p grind-cli -p grind-mac ;;
    tui) build -p grind-cli -p grind-tui ;;
    web)
        page() { "$root/ui_web/build.sh" debug >&2 || die "the page's build failed"; }
        # Whether the page and grind say the same commit, without which they do not talk. Each says
        # the one grind-core was last built at, which may be older than the checkout.
        agree() {
            grep -qa "$("$built/debug/grind" --version | sed -n 's/^commit: \([0-9a-f]*\).*/\1/p')" \
                "$root/ui_web/dist/grind_web_bg.wasm"
        }
        build -p grind-cli
        page
        if ! agree; then
            touch "$root/core/build.rs"
            build -p grind-cli
            page
        fi
        ;;
esac

# The settings live in grind's config directory; an empty one keeps them out of the pictures;
# GRIND_LOCALE and GRIND_LANGUAGE keep the machine's LANG out too.
if [ "$platform" = windows ]; then
    XDG_CONFIG_HOME=$(cygpath -w "$work/config")
else
    XDG_CONFIG_HOME="$work/config"
fi
export XDG_CONFIG_HOME
export GRIND_LOCALE=none GRIND_LANGUAGE=en

GRIND="$built/debug/grind$exe"
sheet() { "$GRIND" sheet "$@" >/dev/null; }
text() { "$GRIND" text "$@" >/dev/null; }

# --- the spreadsheet ------------------------------------------------------------------------
#
# A small design studio's invoice book: who was billed for what, when it falls due, whether it
# was paid, and what was invoiced each month. Two invoices are overdue on the fixed "as of" day.

build_sheet() {
    local book="$1"
    local ink='#1f3a5f' bar='#3d72b4' muted='#6b7280' late='#b3261e'
    local usd=(currency --symbol '$' --grouping)

    sheet new "$book" --force
    sheet locale "$book" en-US
    sheet rename "$book" Sheet1 Invoices
    sheet add "$book" Clients

    # Clients first: the invoices look their payment terms up here.
    cat >"$work/clients.tsv" <<'EOF'
Client	City	Terms (days)	Client since
Willow Street Bakery	Portland	14	2023-03-01
Riverside Library	Madison	30	2024-09-15
Lantern Playhouse	Chicago	30	2022-11-08
North Hill Cycling Club	Boulder	30	2025-04-22
Copper Kettle Tea	Seattle	30	2024-01-10
Bluebell Books	Austin	45	2026-05-19
EOF
    sheet import-csv "$book" "$work/clients.tsv" --at Clients.A1 --delimiter tab --dates
    sheet name "$book" Terms 'Clients.$A$2:$C$7'
    sheet style "$book" Clients.A1:D1 --bold --color white --background "$ink"
    sheet width "$book" Clients.A 5cm
    sheet width "$book" Clients.B:D 3cm

    sheet set "$book" A1 'Invoices 2026'
    sheet style "$book" A1 --bold --size 16pt --color "$ink"
    sheet set "$book" A2 'Kestrel Studio · design and illustration'
    sheet style "$book" A2 --italic --color "$muted"
    sheet merge "$book" A1:D1
    sheet merge "$book" A2:D2
    sheet height "$book" 1 0.9cm
    sheet set "$book" E2 'As of'
    sheet style "$book" E2 --align right --color "$muted"
    sheet set "$book" F2 '=DATE(2026;10;31)'
    sheet format "$book" F2 date
    sheet style "$book" F2 --bold --align right --color "$ink"

    cat >"$work/invoices.tsv" <<'EOF'
Invoice	Client	Project	Issued	Due	Amount	Paid
INV-0418	Willow Street Bakery	Menu boards	2026-06-03		1450
INV-0419	Riverside Library	Reading posters	2026-06-17		2800
INV-0420	Lantern Playhouse	Season brochure	2026-07-01		3250
INV-0421	North Hill Cycling Club	Jersey design	2026-07-15		980
INV-0422	Copper Kettle Tea	Tin labels	2026-07-29		1720
INV-0423	Willow Street Bakery	Window decals	2026-08-06		640
INV-0424	Bluebell Books	Shop signage	2026-08-20		2150
INV-0425	Riverside Library	Annual report	2026-09-02		4400
INV-0426	Lantern Playhouse	Ticket design	2026-09-16		760
INV-0427	Copper Kettle Tea	Gift box	2026-09-30		2380
INV-0428	North Hill Cycling Club	Race poster	2026-10-14		1150
INV-0429	Bluebell Books	Catalog layout	2026-10-27		3600
EOF
    sheet import-csv "$book" "$work/invoices.tsv" --at A3 --delimiter tab --dates
    sheet set "$book" E4 '=[.D4]+VLOOKUP([.B4];Terms;3;0)'
    sheet fill "$book" E4 E5:E15
    sheet format "$book" E4:E15 date
    sheet format "$book" F4:F17 "${usd[@]}"

    # Column G draws the checkboxes; the TRUE or FALSE each sets lives in Z, hidden and far out
    # of view, because a hidden column's text still overflows into the one beside it.
    printf '%s\n' TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE FALSE FALSE FALSE FALSE |
        sheet paste "$book" Z4 -
    sheet hide "$book" Z
    for row in $(seq 4 15); do
        sheet checkbox "$book" "G$row" --link "Z$row"
    done

    sheet set "$book" A16 'Total'
    sheet set "$book" F16 '=SUM([.F4:.F15])'
    sheet set "$book" A17 'Outstanding'
    sheet set "$book" F17 '=SUMIF([.Z4:.Z15];FALSE();[.F4:.F15])'
    sheet style "$book" A16:F16 --bold --color "$ink"
    sheet style "$book" A17:F17 --color "$muted"

    sheet format-table "$book" A3:G15 --name Ledger 2>/dev/null
    sheet style "$book" A3:G3 --bold --color white --background "$ink"
    sheet data-bar "$book" F4:F15 --color "$bar"
    sheet rule "$book" E4:F15 'AND(NOT([.$Z4]);[.$E4]<[.$F$2])' --bold --color "$late"

    # What was invoiced per month, with the chart drawn from it underneath. That way round, a
    # shell whose rows are shorter than GTK's leaves a wider gap rather than an overlap, since a
    # chart is placed in centimetres and not on cells.
    printf '%s\n' $'Month\tInvoiced' Jun Jul Aug Sep Oct | sheet paste "$book" I3 -
    local row month
    for month in 6 7 8 9 10; do
        row=$((month - 2))
        sheet set "$book" "J$row" "=SUMPRODUCT(MONTH([.\$D\$4:.\$D\$15])=$month;[.\$F\$4:.\$F\$15])"
    done
    sheet format "$book" J4:J8 "${usd[@]}" --decimals 0
    sheet style "$book" I3:J3 --bold --color white --background "$ink"

    sheet width "$book" A 2.1cm
    sheet width "$book" B 3.9cm
    sheet width "$book" C 3.1cm
    sheet width "$book" D:E 2.2cm
    sheet width "$book" F 2.4cm
    sheet width "$book" G 1.7cm
    sheet width "$book" H 0.3cm
    sheet width "$book" I:J 2.4cm

    sheet chart-add "$book" --type bar --categories I4:I8 --series J4:J8=J3:J3 \
        --title 'Invoiced per month' --legend none \
        --x 17.9cm --y 6.7cm --width 7cm --height 5cm
    sheet chart-style "$book" 0 --y-gridlines true --series-color "0=$bar"

    sheet recalc "$book"
}

# --- the text document ----------------------------------------------------------------------
#
# A one-page project brief from the same studio: headings, a list, a table, a link.

build_text() {
    local doc="$1"
    text new "$doc" --force
    cat >"$work/brief.md" <<'EOF'
# Riverside Library: Reading Posters

A short brief for the autumn campaign, written after the kickoff meeting on *October 6*.

## What we are making

Six posters for the branch libraries, each one pairing a **single book** with a place in town
where someone might read it. The series runs from November to January and should feel warm,
quiet and a little playful.

- Two sizes: A2 for the branches, A4 for notice boards
- One shared typeface, one accent color per poster
- A short line of text, never more than twelve words

## Schedule

| Step | Who | Due |
|:--|:--|:--|
| Sketches | Kestrel Studio | Oct 20 |
| Feedback | Library staff | Oct 27 |
| Final art | Kestrel Studio | Nov 10 |
| Printing | Harbor Press | Nov 17 |

## Open questions

Do the branches want space for their own opening hours, or should every poster point to the
[library website](https://example.org/library) instead? We will settle this at the next meeting.
EOF
    text import-md "$doc" "$work/brief.md"
    # import-md appends, so the new document's own empty first paragraph goes.
    text delete "$doc" p1
}

# The same studio quoting the poster series on the scratch calculator: an hourly rate and a
# printer's unit price in dollars, hours as a plain count, a discount and sales tax as
# percentages, the deposit, and a font licence bought in euros —
# each shown as what it is, typed without a currency symbol. Linux and --windows only: the Windows
# shell's tape is a modal --render-to does not draw, and the Mac's a window of its own.

build_tape() {
    cat >"$1" <<'EOF'
rate = 95 usd
hours = 42
design = rate * hours
printing = 3 * 245.50 usd
discount = 5%
tax = 8.25%
quote = (design + printing) * (1 - discount) * (1 + tax)
deposit = quote * 30%
fonts = 79 eur
EOF
    # …and the same lines saved as a spreadsheet, each cell formatted as its line was shown.
    "$GRIND" calc --locale en-US --save "${1%.txt}.fods" --force <"$1" >/dev/null
}

build_sheet "$work/invoices.fods"
build_text "$work/brief.fodt"
build_tape "$work/quote.txt"

# --- the pictures ---------------------------------------------------------------------------

# A private Broadway display with a headless browser attached: GTK paces its frames by the
# browser, and a display with none never draws.
broadway() {
    command -v gtk4-broadwayd >/dev/null || die "no gtk4-broadwayd; install it or pass --desktop"
    command -v firefox >/dev/null || die "no firefox to drive Broadway; install it or pass --desktop"
    local display=$((20 + RANDOM % 50))
    gtk4-broadwayd ":$display" >/dev/null 2>&1 &
    pids+=($!)
    sleep 1
    firefox --headless --no-remote --profile "$work/firefox" \
        "http://127.0.0.1:$((8080 + display))/" >/dev/null 2>&1 &
    pids+=($!)
    sleep 6
    unset WAYLAND_DISPLAY DISPLAY
    export GDK_BACKEND=broadway BROADWAY_DISPLAY=":$display"
}

shoot_linux() {
    local sheet_gtk="$built/debug/grind-sheet-gtk" text_gtk="$built/debug/grind-text-gtk"
    local scheme suffix
    if [ -n "$desktop" ]; then
        [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] || die "--desktop needs a desktop session"
    else
        mkdir -p "$work/firefox"
        broadway
    fi
    for scheme in "${schemes[@]}"; do
        suffix=${scheme/light/}
        suffix=${suffix:+-$suffix}
        export ADW_DEBUG_COLOR_SCHEME="prefer-$scheme"
        "$sheet_gtk" "$work/invoices.fods" --render-to "$out/sheet$suffix.png" >/dev/null 2>&1
        "$text_gtk" "$work/brief.fodt" --render-to "$out/text$suffix.png" >/dev/null 2>&1
        "$sheet_gtk" "$work/invoices.fods" --tape-from "$work/quote.txt" \
            --render-to "$out/tape$suffix.png" >/dev/null 2>&1
        "$sheet_gtk" "$work/quote.fods" --render-to "$out/tape-sheet$suffix.png" >/dev/null 2>&1
    done
}

# grind-win32 writes a BMP; .NET makes it a PNG, so nothing needs installing.
shoot_windows() {
    local win32="$built/debug/grind-win32.exe" doc name file
    for doc in sheet:invoices.fods text:brief.fodt; do
        name=${doc%%:*} file=$(cygpath -w "$work/${doc#*:}")
        "$win32" "$file" --render-to "$(cygpath -w "$work/$name.bmp")"
        "$win32" "$file" --render-to "$(cygpath -w "$work/$name-dark.bmp")" --dark
    done
    powershell.exe -NoProfile -Command "
        Add-Type -AssemblyName System.Drawing
        foreach (\$n in 'sheet', 'sheet-dark', 'text', 'text-dark') {
            \$b = [System.Drawing.Bitmap]::new('$(cygpath -w "$work")\\' + \$n + '.bmp')
            \$b.Save('$(cygpath -w "$out")\\' + \$n + '.png', [System.Drawing.Imaging.ImageFormat]::Png)
            \$b.Dispose()
        }"
}

# The same window a person has, photographed from a Windows that is thrown away afterwards.
shoot_windows_vm() {
    mkdir -p "$work/vm"
    cp "$win32" "$work/vm/"
    cp "$work"/{invoices.fods,brief.fodt,quote.txt,quote.fods} "$work/vm/"
    cp "$root/scripts/windows-vm/photograph.ps1" "$work/vm/run.ps1"
    printf '%s\n' "${schemes[@]}" >"$work/vm/schemes.txt"
    # With the settings folder of whoever runs this: libvirt's daemon outlives the script, and the
    # next run would find it looking for the private one.
    (
        if [ -n "$own_config" ]; then XDG_CONFIG_HOME=$own_config; else unset XDG_CONFIG_HOME; fi
        "$root/scripts/windows-vm.sh" run "$work/vm" "$out"
    )
}

# A drive opens a real window, so the picture has the title bar a person sees. The appearance is
# asked of AppKit through its argument domain, which outranks the system setting.
shoot_macos() {
    local mac="$built/debug/grind-mac" doc name file style
    printf 'wait 1.5\nsnap shot\n' >"$work/snap.drive"
    for doc in sheet:invoices.fods text:brief.fodt; do
        name=${doc%%:*} file="$work/${doc#*:}"
        for style in Light Dark; do
            "$mac" "$file" --drive "$work/snap.drive" --out "$work" \
                -AppleInterfaceStyle "$style" >/dev/null
            if [ "$style" = Dark ]; then
                mv "$work/shot.png" "$out/$name-dark.png"
            else
                mv "$work/shot.png" "$out/$name.png"
            fi
        done
    done
}

# The browser version as `grind serve` gives it out, its own look following the browser's.
shoot_web() {
    local port="" scheme base
    mkdir "$work/documents"
    cp "$work"/{invoices.fods,brief.fodt,quote.fods} "$work/documents/"
    "$GRIND" serve "$work/documents" --port 0 --page "$root/ui_web/dist" 2>"$work/serve.log" &
    pids+=($!)
    for _ in $(seq 100); do
        port=$(sed -n 's|.*http://127.0.0.1:\([0-9]*\)/.*|\1|p' "$work/serve.log")
        [ -n "$port" ] && break
        sleep 0.1
    done
    [ -n "$port" ] || die "grind serve did not start: $(cat "$work/serve.log")"
    base="http://127.0.0.1:$port"
    # A document's address has its id, which the server lists beside its name.
    link() {
        node -e 'fetch(process.argv[1] + "/api/v1/docs").then((r) => r.json()).then((all) => {
            const docs = Array.isArray(all) ? all : all.docs;
            console.log(process.argv[1] + "/d/" + docs.find((d) => d.name === process.argv[2]).id);
        })' "$base" "$1"
    }
    for scheme in "${schemes[@]}"; do
        node "$root/scripts/screenshots/photograph.mjs" "$scheme" "$out" "$work" \
            web sheet 127.0.0.1:8080 "$(link invoices.fods)" Outstanding \
            web text 127.0.0.1:8080 "$(link brief.fodt)" 'Open questions'
    done
}

# The terminal shell with each document open, in a terminal of a size the spreadsheet fits in once
# its columns do. The columns are in centimetres, for a proportional font.
shoot_tui() {
    local tui="$built/debug/grind-tui" scheme line
    command -v tmux >/dev/null || die "no tmux to run grind-tui in"
    terminal() { tmux -L "screenshots-$$" -u -f /dev/null "$@"; }
    # Starts grind-tui under a name, in so many rows; the rest is its arguments.
    in_terminal() {
        local name=$1 rows=$2
        shift 2
        terminal new-session -d -s "$name" -x 120 -y "$rows" \
            env GRIND_VIEW_FIT_ON_OPEN=on "$tui" "$@"
    }
    # Writes the screen down once it stands still and shows $2.
    screen() {
        local before="" now
        for _ in $(seq 60); do
            sleep 0.3
            now=$(terminal capture-pane -t "$1" -e -p -N)
            if [ "$now" = "$before" ] && [[ "$now" == *"$2"* ]]; then
                printf '%s\n' "$now" >"$work/$1.screen"
                return
            fi
            before=$now
        done
        die "grind-tui never showed $2"
    }
    in_terminal sheet 30 "$work/invoices.fods"
    in_terminal text 30 "$work/brief.fodt"
    in_terminal tape 16 --tape
    screen tape tape
    while IFS= read -r line; do
        terminal send-keys -t tape -l "$line"
        terminal send-keys -t tape Enter
    done <"$work/quote.txt"
    terminal send-keys -t tape Escape
    screen sheet Outstanding
    screen text 'Open questions'
    screen tape fonts
    terminal kill-server
    for scheme in "${schemes[@]}"; do
        node "$root/scripts/screenshots/photograph.mjs" "$scheme" "$out" "$work" \
            term sheet 'grind-tui invoices.fods' "$work/sheet.screen" \
            term text 'grind-tui brief.fodt' "$work/text.screen" \
            term tape 'grind-tui --tape' "$work/tape.screen"
    done
}

"shoot_$platform"
cp "$work/invoices.fods" "$work/brief.fodt" "$work/quote.txt" "$work/quote.fods" "$out/"
# Of the checkout, and not what `grind --version` says (see `agree`).
git -C "$root" describe --always --dirty --exclude '*' >"$out/version.txt"
pictures=(sheet text)
[[ "$platform" = linux || "$platform" = windows_vm ]] && pictures+=(tape tape-sheet)
[ "$platform" = tui ] && pictures+=(tape)
for picture in "${pictures[@]}"; do
    for scheme in "${schemes[@]}"; do
        file="$picture$([ "$scheme" = light ] || echo "-$scheme").png"
        [ -s "$out/$file" ] || die "$file was not drawn"
    done
done
echo "$out"
