#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/release-notes-test.py — `release-notes.py next`, run in a repository made for each case, and the
# downloads without a version in their names (.github/scripts/unversioned.sh).

import pathlib
import runpy
import shutil
import subprocess
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "release-notes.py"
UNVERSIONED = SCRIPT.parent.parent / ".github/scripts/unversioned.sh"
BREAKING = "### Breaking changes\n\n- A verb is gone.\n  Use the other.\n\n"
CHANGES = "### Changes\n\n- A new verb.\n\n"
FIXES = "### Fixes\n\n- A crash.\n\n"
EMPTY = "### Breaking changes\n\n### Changes\n\n### Fixes\n\n"
RELEASED = "## 0.0.1 — 2026-01-01\n\n### Breaking changes\n\n- An old break.\n"


class Next(unittest.TestCase):
    def run_next(self, unreleased: str, tags: list[str], main: str) -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory() as root:
            repo = pathlib.Path(root)

            def git(*args: str) -> None:
                who = ["-c", "user.name=t", "-c", "user.email=t@example.org"]
                off = ["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]
                subprocess.run(["git", *who, *off, *args], cwd=repo, check=True)

            (repo / "scripts").mkdir()
            shutil.copy(SCRIPT, repo / "scripts")
            (repo / "Cargo.toml").write_text(f'[workspace.package]\nversion = "{main}"\n')
            (repo / "CHANGELOG.md").write_text(f"# Notes\n\n## Unreleased\n\n{unreleased}{RELEASED}")
            git("init", "-q")
            git("remote", "add", "origin", ".")
            git("commit", "-q", "--allow-empty", "-m", "x")
            for tag in tags:
                git("tag", "-a", tag, "-m", tag)
            return subprocess.run(
                ["python3", repo / "scripts/release-notes.py", "next"], capture_output=True, text=True
            )

    def check(self, unreleased: str, tags: list[str], main: str, version: str, *why: str) -> None:
        done = self.run_next(unreleased, tags, main)
        self.assertEqual((done.returncode, done.stdout), (0, version + "\n"), done.stderr)
        for part in why:
            self.assertIn(part, done.stderr)
        self.assertNotIn("An old break", done.stderr)

    def test_each_heading_from_1_0(self):
        tags = ["v1.2.3"]
        self.check(BREAKING + CHANGES + FIXES, tags, "1.2.4-dev", "2.0.0", "A verb is gone.\n  Use the other.")
        self.check(EMPTY.replace("### Changes\n\n", CHANGES), tags, "1.2.4-dev", "1.3.0", "A new verb.")
        self.check(FIXES, tags, "1.2.4-dev", "1.2.4", "A crash.")

    def test_each_heading_before_1_0(self):
        tags = ["v0.9.1"]
        self.check(BREAKING + CHANGES + FIXES, tags, "0.9.2-dev", "0.10.0", "A verb is gone.", "before 1.0")
        self.check(CHANGES + FIXES, tags, "0.9.2-dev", "0.9.2", "A new verb.")
        self.check(FIXES, tags, "0.9.2-dev", "0.9.2", "A crash.")

    def test_an_empty_section_is_a_patch(self):
        self.check(EMPTY, ["v1.2.3"], "1.2.4-dev", "1.2.4", "nothing under Unreleased")

    def test_mains_version_is_a_floor(self):
        self.check(FIXES, ["v0.9.1"], "1.0.0-dev", "1.0.0", "A crash.", "Main's own version is higher")
        self.check(BREAKING, ["v1.2.3"], "1.4.0-dev", "2.0.0")

    def test_no_tag_releases_mains_version(self):
        self.check(BREAKING, [], "0.1.0-dev", "0.1.0", "first release")

    def test_the_latest_tag_is_the_highest_release(self):
        self.check(FIXES, ["v0.10.0", "v0.9.9", "v0.11.0-rc1", "nightly"], "0.10.1-dev", "0.10.1")

    def test_a_line_under_another_heading_is_refused(self):
        for unreleased in ["### Breaking Changes\n\n- A slip.\n\n", "- A slip.\n\n"]:
            done = self.run_next(unreleased, ["v1.2.3"], "1.2.4-dev")
            self.assertEqual((done.returncode, done.stdout), (1, ""))
            self.assertIn("A slip.", done.stderr)


class Unversioned(unittest.TestCase):
    """Each copy is of a file the release page links to, under a name that is never changed."""

    NAMES = {
        "grind-x86_64.msi": "grind-1.2.3-x86_64.msi",
        "Grind.pkg": "Grind-1.2.3.pkg",
        "grind-sheet-gtk_amd64.deb": "grind-sheet-gtk_1.2.3-1_amd64.deb",
        "grind-text-gtk_amd64.deb": "grind-text-gtk_1.2.3-1_amd64.deb",
        "grind-sheet-gtk.x86_64.rpm": "grind-sheet-gtk-1.2.3-1.x86_64.rpm",
        "grind-text-gtk.x86_64.rpm": "grind-text-gtk-1.2.3-1.x86_64.rpm",
    }

    def test_copies_of_what_the_page_links(self):
        page = runpy.run_path(str(SCRIPT))["downloads"]("1.2.3", "o/r")
        with tempfile.TemporaryDirectory() as root:
            release = pathlib.Path(root)
            for name in self.NAMES.values():
                self.assertIn(f"/v1.2.3/{name})", page)
                (release / name).write_text(name)
            subprocess.run([UNVERSIONED, "1.2.3", release], check=True)
            made = {p.name: p.read_text() for p in release.iterdir() if "1.2.3" not in p.name}
        self.assertEqual(made, self.NAMES)

    def test_a_missing_file_fails(self):
        with tempfile.TemporaryDirectory() as root:
            done = subprocess.run([UNVERSIONED, "1.2.3", root], capture_output=True)
        self.assertNotEqual(done.returncode, 0)


class Flatpaks(unittest.TestCase):
    def test_each_command_installs_one_bundle(self):
        """`flatpak install` refuses a second file: "Too many arguments"."""
        page = runpy.run_path(str(SCRIPT))["downloads"]("1.2.3", "o/r")
        installs = [line for line in page.splitlines() if line.startswith("flatpak install ")]
        self.assertEqual(
            installs,
            [f"flatpak install --user ./io.github.fwilhe2.{app}-1.2.3-x86_64.flatpak" for app in ("Sheet", "Text")],
        )


if __name__ == "__main__":
    unittest.main()
