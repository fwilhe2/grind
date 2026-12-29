#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Runs of identical lines that two or more clients hold, longest first.

Usage: shared_lines.py [MIN_LINES]     (default 6; run from the repository root)

Blank lines, comments, imports, attributes, lone brackets and test modules do not count.
A run between the two GTK windows alone is listed apart: it is usually toolkit code.
"""

import re
import sys
from collections import defaultdict
from pathlib import Path

CLIENTS = ["ui_sheet_gtk", "ui_text_gtk", "ui_tui", "ui_web", "ui_win32", "ui_mac", "cli"]
GTK = {"ui_sheet_gtk", "ui_text_gtk"}
NOISE = re.compile(r"^(//|use |pub use |#!?\[|[\W_]*$)")


def lines_of(path):
    kept = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if re.match(r"(pub(\(.*\))? )?mod tests\b", line):
            break
        line = line.strip()
        if not NOISE.match(line):
            kept.append((number, line))
    return kept


def main():
    size = int(sys.argv[1]) if len(sys.argv) > 1 else 6
    files = {}
    for client in CLIENTS:
        paths = sorted(Path(client, "src").rglob("*.rs"))
        if not paths:
            sys.exit(f"no sources in {client}/src: run this from the repository root")
        for path in paths:
            files[path] = (client, lines_of(path))

    places = defaultdict(list)
    for path, (_, lines) in files.items():
        for at in range(len(lines) - size + 1):
            places[tuple(text for _, text in lines[at : at + size])].append((path, at))

    def client(place):
        return files[place[0]][0]

    def line(place, ahead):
        path, at = place
        lines = files[path][1]
        return lines[at + ahead][1] if at + ahead < len(lines) else None

    def previous(place):
        path, at = place
        return files[path][1][at - 1][1] if at else None

    runs = []
    for found in places.values():
        if len({client(place) for place in found}) < 2:
            continue
        # Inside a longer run that starts earlier in every place.
        before = {previous(place) for place in found}
        if len(before) == 1 and None not in before:
            continue
        length = size
        while len(after := {line(place, length) for place in found}) == 1 and None not in after:
            length += 1
        runs.append((length, found))
    runs.sort(key=lambda run: (-run[0], str(run[1])))

    shared = [run for run in runs if not {client(p) for p in run[1]} <= GTK]
    gtk = [run for run in runs if {client(p) for p in run[1]} <= GTK]
    for title, group in [("Across clients", shared), ("The two GTK windows only", gtk)]:
        print(f"\n{title}: {len(group)}")
        for length, found in group:
            path, at = found[0]
            print(f"{length:4} lines  {files[path][1][at][1][:70]}")
            for path, at in found:
                print(f"            {path}:{files[path][1][at][0]}")


main()
