#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/user-guide-pictures.py — make every picture in the user guide a 256-colour palette PNG,
# alpha kept, then export the Markdown again. Run it after adding or replacing a screenshot:
# the guide is compiled into every binary, and a screenshot quantised this way is a third of its
# size and looks the same. `text/tests/exported_docs.rs` fails while a picture is not one.
#
# Needs Pillow (`python3 -m pip install pillow`, or the distribution's python3-pillow). Only the
# pictures' bytes change: the rest of the .fodt is left as it was written.

import base64
import io
import pathlib
import re
import shutil
import subprocess
import sys

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
SOURCE = ROOT / "doc/user-guide.fodt"
EXPORT = ROOT / "doc/user-guide.md"
PICTURES = ROOT / "doc/user-guide.images"
PNG = b"\x89PNG\r\n\x1a\n"
PALETTE = 3


def is_palette(data: bytes) -> bool:
    """A PNG whose IHDR says colour type 3."""
    return data.startswith(PNG) and data[25] == PALETTE


def quantised(data: bytes) -> bytes:
    image = Image.open(io.BytesIO(data))
    image = image.convert("RGBA" if "A" in image.getbands() else "RGB")
    method = Image.Quantize.FASTOCTREE if image.mode == "RGBA" else Image.Quantize.MEDIANCUT
    out = io.BytesIO()
    image.quantize(256, method=method, dither=Image.Dither.NONE).save(out, "PNG", optimize=True)
    return out.getvalue()


def main() -> int:
    text = SOURCE.read_text(encoding="utf-8")
    before = after = 0

    def replace(match: re.Match) -> str:
        nonlocal before, after
        data = base64.b64decode(match.group(1))
        before += len(data)
        if data.startswith(PNG) and not is_palette(data):
            data = quantised(data)
        after += len(data)
        return f"<office:binary-data>{base64.b64encode(data).decode('ascii')}</office:binary-data>"

    text = re.sub(r"<office:binary-data>\s*(.*?)\s*</office:binary-data>", replace, text, flags=re.S)
    SOURCE.write_text(text, encoding="utf-8")
    print(f"pictures: {before // 1024} KiB -> {after // 1024} KiB")

    # A picture's file is named after its bytes, so the old ones go before the export.
    shutil.rmtree(PICTURES, ignore_errors=True)
    subprocess.run(
        ["cargo", "run", "-q", "-p", "grind-cli", "--", "text", "export-md",
         str(SOURCE), "--out", str(EXPORT)],
        cwd=ROOT,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
