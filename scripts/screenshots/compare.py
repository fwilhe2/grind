#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# compare.py — the README's pictures in images/ beside new ones, for `screenshots.sh --compare` and
# `--images`:
#
#   compare.py shells                     the shells the pictures are of, one a line
#   compare.py report SHELL...            what changed, of the shells just photographed
#   compare.py replace SHELL...           the same, and the changed ones put in place
#
# A picture's name says what it is of: `sheet-web.png` is screenshots/web/sheet.png, and one that names
# no shell, `sheet.png`, is Linux's. Needs Pillow, as user-guide-pictures.py does. compare-test.py tests
# it.

import pathlib
import shutil
import sys

try:
    from PIL import Image, ImageChops
except ImportError:
    sys.exit("compare: needs Pillow: the distribution's python3-pillow, or pip install pillow")

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
SHELLS = ("linux", "windows", "macos", "web", "tui")
# How far a colour may be off, of 255, and still be the same to look at.
NEAR = 8
# A blinking text cursor is in one picture and not in the next: a change no larger is none.
CURSOR = (2, 40)


def source(name: str) -> tuple[str, str]:
    """The shell a picture is of, and its name among that shell's pictures."""
    picture, _, shell = name.removesuffix(".png").rpartition("-")
    if picture and shell in SHELLS:
        return shell, f"{picture}.png"
    return "linux", name


def difference(old: Image.Image, new: Image.Image) -> tuple[int, Image.Image] | None:
    """How many pixels differ and a mask of them; None when the two are not of one size."""
    if old.size != new.size:
        return None
    most = None
    for channel in ImageChops.difference(old, new).split():
        most = channel if most is None else ImageChops.lighter(most, channel)
    mask = most.point(lambda off: 255 if off > NEAR else 0)
    return mask.histogram()[255], mask


def cursor(mask: Image.Image) -> bool:
    """Whether all that changed would fit in a text cursor."""
    left, top, right, bottom = mask.getbbox()
    return right - left <= CURSOR[0] and bottom - top <= CURSOR[1]


def beside(old: Image.Image, new: Image.Image, mask: Image.Image | None) -> Image.Image:
    """The old one, the new one, and the new one faded but for what changed."""
    pictures = [old, new]
    if mask:
        faded = Image.blend(new, Image.new("RGBA", new.size, "white"), 0.8)
        faded.paste(Image.new("RGBA", new.size, "#d00000"), (0, 0), mask)
        pictures.append(faded)
    out = Image.new("RGBA", (sum(p.width + 20 for p in pictures), max(p.height for p in pictures)), "#888")
    at = 0
    for picture in pictures:
        out.paste(picture, (at, 0), picture)
        at += picture.width + 20
    return out


def compare(root: pathlib.Path, shells: list[str], replace: bool) -> tuple[list[str], int]:
    """A line for every picture of images/, and how many of them could not be compared."""
    lines, missed = [], 0
    look = root / "screenshots/compare"
    shutil.rmtree(look, ignore_errors=True)
    for path in sorted((root / "images").glob("*.png")):
        shell, name = source(path.name)
        shot = root / "screenshots" / shell / name
        if shell not in shells or not shot.exists():
            missed += 1
            lines.append(f"NOT CHECKED  {path.name}: no new picture of it")
            continue
        old, new = (Image.open(p).convert("RGBA") for p in (path, shot))
        found = difference(old, new)
        if found and (found[0] == 0 or cursor(found[1])):
            lines.append(f"same         {path.name}")
            continue
        if found:
            count, mask = found
            left, top, right, bottom = mask.getbbox()
            share = 100 * count / (old.width * old.height)
            what = f"{count} pixels ({share:.2g} %), all in {right - left} x {bottom - top} at {left}, {top}"
        else:
            mask, what = None, f"{old.width} x {old.height} is now {new.width} x {new.height}"
        look.mkdir(parents=True, exist_ok=True)
        beside(old, new, mask).save(look / path.name)
        if replace:
            shutil.copyfile(shot, path)
        lines.append(f"{'REPLACED' if replace else 'CHANGED':12} {path.name}: {what}")
    return lines, missed


def main() -> int:
    mode, *shells = sys.argv[1:] or [""]
    if mode == "shells":
        print(*sorted({source(p.name)[0] for p in (ROOT / "images").glob("*.png")}), sep="\n")
        return 0
    if mode not in ("report", "replace"):
        sys.exit("usage: compare.py shells | report SHELL... | replace SHELL...")
    lines, missed = compare(ROOT, shells, mode == "replace")
    print(*lines, sep="\n")
    if (ROOT / "screenshots/compare").exists():
        print("old, new and what changed, side by side: screenshots/compare/")
    return 1 if missed else 0


if __name__ == "__main__":
    sys.exit(main())
