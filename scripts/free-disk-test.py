#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/free-disk-test.py — `free-disk.py`, run over a folder made for each case.

import fcntl
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "free-disk.py"


class FreeDisk(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name).resolve()
        self.debug = self.built("target/debug")

    def built(self, name):
        folder = self.root / name
        (folder / "build").mkdir(parents=True)
        (folder / "build" / "a.rlib").write_bytes(b"x" * 9000)
        (folder / ".cargo-lock").touch()
        return folder

    def run_it(self, *args):
        run = subprocess.run([SCRIPT, *args, self.root], capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout

    def test_lists_and_deletes_nothing_unasked(self):
        self.assertIn(str(self.debug), self.run_it())
        self.assertTrue((self.debug / "build" / "a.rlib").exists())

    def test_deletes_every_build_folder_and_nothing_else(self):
        cross = self.built("target/wasm32-wasip3/release")
        nested = self.built("target/tmp/lint/debug")
        kept = [self.root / "target/tmp/wt/notes.md", self.root / "src/debug/main.rs"]
        for file in kept:
            file.parent.mkdir(parents=True)
            file.write_text("mine")
        self.run_it("--delete")
        for folder in (self.debug, cross, nested):
            self.assertFalse(folder.exists(), folder)
        for file in kept:
            self.assertEqual(file.read_text(), "mine")

    def test_a_link_out_of_a_build_folder_is_not_followed(self):
        (self.root / "mine").mkdir()
        (self.root / "mine" / "a").touch()
        (self.debug / "link").symlink_to(self.root / "mine")
        self.run_it("--delete")
        self.assertFalse(self.debug.exists())
        self.assertTrue((self.root / "mine" / "a").exists())

    def test_keeps_one_cargo_is_building_in(self):
        with open(self.debug / ".cargo-lock", "rb") as file:
            fcntl.flock(file, fcntl.LOCK_EX)
            self.assertIn("cargo is building", self.run_it("--delete"))
        self.assertTrue((self.debug / "build" / "a.rlib").exists())

    def test_keeps_one_with_a_git_checkout_inside(self):
        (self.debug / "build" / "wt").mkdir()
        (self.debug / "build" / "wt" / ".git").touch()
        self.assertIn("git checkout", self.run_it("--delete"))
        self.assertTrue(self.debug.exists())

    @unittest.skipUnless(sys.platform == "linux", "asks /proc")
    def test_keeps_one_a_program_runs_from(self):
        program = shutil.copy(shutil.which("sleep"), self.debug / "sleep")
        process = subprocess.Popen([program, "60"])
        self.addCleanup(process.wait)
        self.addCleanup(process.kill)
        self.assertIn("is running", self.run_it("--delete"))
        self.assertTrue(self.debug.exists())


if __name__ == "__main__":
    unittest.main()
