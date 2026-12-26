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
import struct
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


# A table as a browser and an office suite put one on the clipboard.
HTML = [
    "<table><tr><th>Name</th><th>Amount</th></tr><tr><td>M&uuml;ller<br>AG</td>"
    "<td>1.234,50&nbsp;&euro;</td></tr></table>",
    '<html><body><!--StartFragment--><table border="1"><tbody><tr><td colspan="2" rowspan="2">'
    "<p>a</p><p>b &#8364; &#x20AC;</p></td><td>c</td></tr><tr><td/></tr></tbody></table>"
    "<!--EndFragment--></body></html>",
]


def words(line, wide, kept):
    """A line of `drawn.txt` as bytes, in the notation `bytes` in print/src/metafile/mod.rs reads."""
    out = b""
    for word in line.split():

        def whole(text, size):
            n = int(text[1:], 16) if text[0] == "#" else int(text)
            return (n & (1 << 64) - 1).to_bytes(8, "little")[:size]

        first, rest = word[0], word[1:]
        if first in "wd":
            out += whole(rest, 2 if first == "w" else 4)
        elif first == "f":
            out += struct.pack("<f", float(rest))
        elif first == "x":
            out += bytes.fromhex(rest)
        elif first == "'":
            out += rest.rstrip("'").replace("_", " ").encode("latin-1")
        elif first == '"':
            out += rest.rstrip('"').replace("_", " ").encode("utf-16-le")
        elif first == "@":
            out = out[: int(rest)].ljust(int(rest), b"\0")
        elif first == "$":
            out += kept[rest]
        else:
            out += whole(word, wide)
    return out


def metafiles(text):
    """The metafiles print/tests/data/metafile/drawn.txt describes, a record to a line."""
    kept, files, title = {}, [], ""
    for line in map(str.strip, text.splitlines()):
        word, _, rest = line.partition(" ")
        if not word or word.startswith("//"):
            continue
        if word == "###":
            title = rest
            files.append(b"")
        elif word == "let":
            name, _, value = rest.partition(" = ")
            kept[name] = words(value, 4, kept)
        elif word == "bytes":
            files[-1] += words(rest, 4, kept)
        else:
            times = 1
            if word[0] == "*":
                times = int(word[1:])
                word, _, rest = rest.partition(" ")
            kind = word.split(":")[0]
            if title.startswith("emf"):
                body = words(f"{kind} 0 {rest}", 4, kept)
                record = body[:4] + struct.pack("<I", len(body)) + body[8:]
            else:
                body = words(rest, 2, kept)
                body += b"\0" * (len(body) % 2)
                record = struct.pack("<IH", 3 + len(body) // 2, int(kind, 16)) + body
            files[-1] += record * times
    return files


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
            "sheet_projection",
            "text_projection",
            "evaluate",
            "html",
            "metafile",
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
            for target in ["formula", "evaluate"]:
                added[target] += add(target, html.unescape(formula.decode()).encode())
    for path in texts:
        added["text_document"] += add("text_document", path.read_bytes())
        added["text_content"] += add("text_content", content(path))
    for path in projections:
        for target in ["sheet_document", "text_document"]:
            added[target] += add(target, path.read_bytes())
        # The projection targets write the line that says which kind it is themselves.
        for target, kind in [("sheet_projection", b"grind spreadsheet"), ("text_projection", b"grind text")]:
            _, found, body = path.read_bytes().partition(kind)
            if found:
                added[target] += add(target, body)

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

    for written in HTML:
        added["html"] += add("html", written.encode())

    drawn = ROOT / "print/tests/data/metafile/drawn.txt"
    for data in metafiles(drawn.read_text(encoding="utf-8")):
        added["metafile"] += add("metafile", data)

    for target, count in added.items():
        print(f"{target}: {count} added", file=sys.stderr)


if __name__ == "__main__":
    main()
