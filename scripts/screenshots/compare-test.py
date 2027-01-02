#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The tests of compare.py; needs Pillow, so CI does not run it.

import importlib.util
import pathlib
import tempfile
import unittest

from PIL import Image

spec = importlib.util.spec_from_file_location("compare", pathlib.Path(__file__).with_name("compare.py"))
compare = importlib.util.module_from_spec(spec)
spec.loader.exec_module(compare)


class Compare(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name)

    def draw(self, path, color="white", size=(40, 30), dot=None, at=(5, 6, 8, 10)):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        picture = Image.new("RGBA", size, color)
        if dot:
            picture.paste(dot, at)
        picture.save(path)
        return path

    def test_a_name_says_its_shell(self):
        self.assertEqual(compare.source("sheet.png"), ("linux", "sheet.png"))
        self.assertEqual(compare.source("sheet-web.png"), ("web", "sheet.png"))
        self.assertEqual(compare.source("tape-sheet-windows.png"), ("windows", "tape-sheet.png"))
        self.assertEqual(compare.source("sheet-dark.png"), ("linux", "sheet-dark.png"))

    def test_only_what_changed_is_reported_and_replaced(self):
        same = self.draw("images/sheet.png").read_bytes()
        self.draw("screenshots/linux/sheet.png", color="#fefefe")  # Too close to see.
        text = self.draw("images/text.png")
        self.draw("screenshots/linux/text.png", dot="black")
        before = text.read_bytes()
        lines, missed = compare.compare(self.root, ["linux"], replace=False)
        self.assertEqual((lines[0].split()[0], missed), ("same", 0))
        self.assertEqual(lines[1], "CHANGED      text.png: 12 pixels (1 %), all in 3 x 4 at 5, 6")
        self.assertEqual(text.read_bytes(), before)
        self.assertTrue((self.root / "screenshots/compare/text.png").exists())
        compare.compare(self.root, ["linux"], replace=True)
        self.assertEqual(text.read_bytes(), (self.root / "screenshots/linux/text.png").read_bytes())
        self.assertEqual((self.root / "images/sheet.png").read_bytes(), same)

    def test_a_blinking_cursor_is_no_change(self):
        self.draw("images/tape.png")
        self.draw("screenshots/linux/tape.png", dot="black", at=(5, 6, 6, 25))
        lines, _ = compare.compare(self.root, ["linux"], replace=False)
        self.assertEqual(lines, ["same         tape.png"])

    def test_another_size_is_a_change(self):
        self.draw("images/sheet.png")
        self.draw("screenshots/linux/sheet.png", size=(50, 30))
        lines, _ = compare.compare(self.root, ["linux"], replace=False)
        self.assertEqual(lines, ["CHANGED      sheet.png: 40 x 30 is now 50 x 30"])

    def test_a_shell_not_photographed_is_not_judged_by_an_old_picture(self):
        old = self.draw("images/sheet-tui.png").read_bytes()
        self.draw("screenshots/tui/sheet.png", color="black")
        lines, missed = compare.compare(self.root, ["linux"], replace=True)
        self.assertEqual((lines[0].split()[:2], missed), (["NOT", "CHECKED"], 1))
        self.assertEqual((self.root / "images/sheet-tui.png").read_bytes(), old)


if __name__ == "__main__":
    unittest.main()
