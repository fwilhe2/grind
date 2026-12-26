#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

"""Seed each target's corpus in fuzz/corpus/ from the documents the repository vendors.

Adds files and never removes one, so a corpus a run has grown keeps what it found. Documents
over SIZE are left out: libFuzzer mutates every input up to the longest, and a megabyte of XML
per run is slow to mutate and slower to read.
"""

import hashlib
import html
import re
import subprocess
import sys
import zipfile
from pathlib import Path

FUZZ = Path(__file__).resolve().parent
ROOT = FUZZ.parent
SIZE = 64 * 1024


def tracked(*patterns):
    out = subprocess.run(
        ["git", "ls-files", "-z", "--", *patterns],
        cwd=ROOT,
        check=True,
        capture_output=True,
    ).stdout
    return [ROOT / p for p in out.decode().split("\0") if p]


def add(target, data):
    if not data or len(data) > SIZE:
        return 0
    corpus = FUZZ / "corpus" / target
    corpus.mkdir(parents=True, exist_ok=True)
    path = corpus / hashlib.sha1(data).hexdigest()
    if path.exists():
        return 0
    path.write_bytes(data)
    return 1


def content(path):
    """A document's content.xml: the part itself in a package, the whole file in the flat form."""
    if zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as z:
            return z.read("content.xml")
    return path.read_bytes()


# The parts each import target's input holds, NUL between them, as open/tests/fuzz/mod.rs
# zips them.
WORKBOOK = [
    "[Content_Types].xml",
    "_rels/.rels",
    "xl/workbook.xml",
    "xl/_rels/workbook.xml.rels",
    "xl/worksheets/sheet1.xml",
    "xl/sharedStrings.xml",
]
WORD = [
    "[Content_Types].xml",
    "_rels/.rels",
    "word/document.xml",
    "word/_rels/document.xml.rels",
    "word/styles.xml",
    "word/numbering.xml",
]

# The repository vendors one CSV: quoting, separators, numbers in two locales and dates.
CSV = [
    'Name,Amount,Date\n"Smith, J.",1234.5,2026-12-21\n"say ""hi""",-0.5e3,\n',
    "Name;Betrag;Datum\r\nMüller;1.234,50;21.12.2026\r\n;;\r\n",
    "a\tb\tc\n1\t=1+1\t50 %\n'0012\tTRUE\t\n",
]

# One paragraph of very many pieces, just under SIZE: opening one took time by the square of them.
MARKDOWN = ["*a _b " * 10_000, "[" * 20_000 + "](" * 20_000]

# Tapes as `doc/calc.md` §4 writes them: names, handles, currencies, percentages, a comparison.
TAPE = [
    "vat = 19%\nnet = 1200 EUR\nnet*(1+vat)\n#3/12\n",
    "eur_per_usd = 92 eur / 100 usd\nprice = USD 250\nprice * eur_per_usd\n=#3>200\n",
    "a = 1\nb = a + 1\nSUM(a;b;#2)\nROUND(#3/7;2)\n\"text\" & a\n",
]


def parts(path, names):
    if not zipfile.is_zipfile(path):
        return b""
    with zipfile.ZipFile(path) as z:
        held = set(z.namelist())
        return b"\0".join(z.read(n) if n in held else b"" for n in names)


def main():
    added = dict.fromkeys(
        [
            "formula",
            "sheet_document",
            "sheet_content",
            "text_document",
            "text_content",
            "xlsx",
            "docx",
            "csv",
            "markdown",
            "tape",
        ],
        0,
    )
    sheets = tracked("*.fods", "*.ods")
    texts = tracked("*.fodt", "*.odt")
    projections = tracked("*.grind")

    for path in sheets:
        added["sheet_document"] += add("sheet_document", path.read_bytes())
        added["sheet_content"] += add("sheet_content", content(path))
        for formula in re.findall(rb'table:formula="([^"]*)"', path.read_bytes()):
            added["formula"] += add("formula", html.unescape(formula.decode()).encode())
    for path in texts:
        added["text_document"] += add("text_document", path.read_bytes())
        added["text_content"] += add("text_content", content(path))
    for path in projections:
        for target in ["sheet_document", "text_document"]:
            added[target] += add(target, path.read_bytes())

    for path in tracked("*.xlsx"):
        added["xlsx"] += add("xlsx", parts(path, WORKBOOK))
    for path in tracked("*.docx"):
        added["docx"] += add("docx", parts(path, WORD))
    for path in tracked("*.csv", "*.tsv"):
        added["csv"] += add("csv", path.read_bytes())
    for written in CSV:
        added["csv"] += add("csv", written.encode())
    for path in tracked("*.md"):
        added["markdown"] += add("markdown", path.read_bytes())

    for written in MARKDOWN:
        added["markdown"] += add("markdown", written.encode())

    for written in TAPE:
        added["tape"] += add("tape", written.encode())

    for target, count in added.items():
        print(f"{target}: {count} added", file=sys.stderr)


if __name__ == "__main__":
    main()
