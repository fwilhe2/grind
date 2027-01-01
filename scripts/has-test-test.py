#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/has-test-test.py — `has-test.py`, run in a repository made for each case.

import pathlib
import subprocess
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "has-test.py"
NOTES = "# Notes\n\n## Unreleased\n\n### Changes\n{new}\n## 0.1.0\n\n- Old.{old}\n"
NOTE = {"CHANGELOG.md": NOTES.format(new="\n- A Save button.\n", old="")}
CODE = {"ui/src/main.rs": "fn main() { save(); }\n"}


class HasTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo = pathlib.Path(folder.name)
        self.git("init", "-q")
        self.commit({"CHANGELOG.md": NOTES.format(new="", old=""), "ui/src/main.rs": "fn main() {}\n"})
        self.git("tag", "base")

    def git(self, *args: str, name: str = "t") -> None:
        who = ["-c", f"user.name={name}", "-c", "user.email=t@example.org"]
        off = ["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
        subprocess.run(["git", *who, *off, *args], cwd=self.repo, check=True)

    def commit(self, files: dict[str, str], message: str = "A change", name: str = "t") -> None:
        for path, text in files.items():
            file = self.repo / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message, name=name)

    def run_it(self, base: str = "base") -> subprocess.CompletedProcess:
        return subprocess.run(["python3", SCRIPT, base], cwd=self.repo, capture_output=True, text=True)

    def passes(self, files: dict[str, str], **more: str) -> None:
        self.commit(files, **more)
        done = self.run_it()
        self.assertEqual((done.returncode, done.stderr), (0, ""))

    def fails(self, files: dict[str, str], **more: str) -> str:
        self.commit(files, **more)
        done = self.run_it()
        self.assertEqual(done.returncode, 1, done.stderr)
        return done.stderr

    def test_a_note_and_code_without_a_test_is_named(self):
        said = self.fails(NOTE | CODE, message="Save from the bar\n\nMore.")
        self.assertIn(" Save from the bar\n", said)
        self.assertIn("No-Test:", said)

    def test_each_kind_of_test_counts(self):
        for path in ("ui/tests/save.rs", "ui_win32/drive/save.drive", "ui_web/smoke.js",
                     "scripts/x-test.py", "text/src/app/tests.rs", "text/src/properties.rs"):
            with self.subTest(path):
                self.passes(NOTE | CODE | {path: "x\n"})
                self.git("reset", "-q", "--hard", "base")
        for line in ("#[test]", "    #[gtk::test]", "proptest! {", "    assert_eq!(saved(), 1);"):
            with self.subTest(line):
                self.passes(NOTE | {"ui/src/main.rs": f"fn main() {{}}\n{line}\n"})
                self.git("reset", "-q", "--hard", "base")

    def test_what_looks_like_a_test_and_is_none(self):
        for path, text in (("cli/tests/data/commands.txt", "save\n"), ("cli/tests/parity.rs", "x\n"),
                           ("core/tests/third_party.rs", "x\n"), ("ui/src/latest.rs", "x\n"),
                           ("ui/src/check.rs", "debug_assert!(saved);\n")):
            with self.subTest(path):
                self.fails(NOTE | CODE | {path: text})
                self.git("reset", "-q", "--hard", "base")

    def test_a_test_taken_away_is_none(self):
        self.commit({"ui/tests/save.rs": "a\nb\n"})
        self.git("tag", "-f", "base")
        self.fails(NOTE | CODE | {"ui/tests/save.rs": "a\n"})

    def test_a_reason_in_the_message_is_enough_and_an_empty_one_is_not(self):
        self.passes(NOTE | CODE, message="Save\n\nNo-Test: the icon only\n\nCo-Authored-By: x <x@example.org>")
        self.git("reset", "-q", "--hard", "base")
        self.fails(NOTE | CODE, message="Save\n\nNo-Test:\n\nMore.")

    def test_what_asks_for_no_test(self):
        for name, files in {
            "no note": CODE,
            "a note of an old release": CODE | {"CHANGELOG.md": NOTES.format(new="", old="\n- Older.")},
            "a heading": CODE | {"CHANGELOG.md": NOTES.format(new="\n### Fixes\n", old="")},
            "no code": NOTE | {"doc/a.md": "x\n", ".github/scripts/a.sh": "x\n", "examples/a.sh": "x\n"},
        }.items():
            with self.subTest(name):
                self.passes(files)
                self.git("reset", "-q", "--hard", "base")
        self.passes(NOTE | CODE, name="dependabot[bot]")

    def test_each_commit_stands_by_itself_and_only_those_since_the_base_are_read(self):
        self.commit(NOTE | CODE, message="Without")
        said = self.fails({"ui/tests/save.rs": "x\n"}, message="The test, later")
        self.assertIn("Without", said)
        self.assertNotIn("later", said)
        self.assertEqual(self.run_it("HEAD^").returncode, 0)

    def test_a_base_that_is_not_there_is_an_error(self):
        done = self.run_it("nowhere")
        self.assertEqual(done.returncode, 1)
        self.assertIn("nowhere", done.stderr)

    def test_a_persons_diff_settings_change_nothing(self):
        for key, value in (("diff.noprefix", "true"), ("color.ui", "always"), ("core.quotePath", "true")):
            self.git("config", key, value)
        self.passes(NOTE | CODE | {"ui/tests/größe.rs": "x\n"})


if __name__ == "__main__":
    unittest.main()
