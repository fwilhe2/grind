#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# has-test.py — every feature and every fix comes with a test (CONTRIBUTING.md, "A test with every
# change"):
#
#   scripts/has-test.py [BASE]      # the commits since BASE, by default origin/main
#
# A commit that adds a line under CHANGELOG.md's `## Unreleased` and changes code has to add to a
# test as well, or say why not in a line of its message:
#
#   No-Test: the button's icon only
#
# Exits with 1 and names each commit that does neither. has-test-test.py tests it.

import re
import subprocess
import sys

CHANGELOG = "CHANGELOG.md"
UNRELEASED = "## Unreleased"
CODE = re.compile(r"\.(rs|js|html|css|py|sh|ps1)$")
# Samples, documents and what builds a release: nothing a test of grind would notice.
NOT_CODE = re.compile(r"^(examples|doc|\.claude|\.github)/")
TEST_PATH = re.compile(
    r"(^|/)(tests?|drive)/|(^|/)tests\.rs$|(^|/)properties\.rs$|(^|/)[\w-]*smoke[\w-]*\.(sh|js)$|-test\.py$"
)
# Lists under tests/ that a change has to update to pass at all, which say nothing of what it does.
LISTS = re.compile(
    r"^(cli/tests/(data/commands\.txt|simplicity\.rs|parity\.rs)|core/tests/third_party\.rs)$"
)
TEST_LINE = re.compile(r"#\[(\w+::)?test\b|\bproptest!|\bassert\w*!")
REASON = re.compile(r"^No-Test:[ \t]*\S", re.MULTILINE)


def git(*args: str) -> str:
    done = subprocess.run(["git", *args], capture_output=True, check=False)
    if done.returncode:
        sys.exit(f"has-test: git {args[0]}: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout.decode(errors="replace")


def added(commit: str) -> dict[str, list[tuple[int, str]]]:
    """Each file the commit adds lines to, with the lines and their numbers."""
    files: dict[str, list[tuple[int, str]]] = {}
    # Spelled out, since a person's settings change what a diff looks like.
    diff = git(
        "-c", "core.quotePath=false", "diff-tree", "--root", "-r", "-M", "-p", "-U0", "--no-color",
        "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/", "--no-commit-id", commit,
    )  # fmt: skip
    path, number, left = "", 0, 0
    for line in diff.split("\n"):
        if left and line.startswith("+"):
            files.setdefault(path, []).append((number, line[1:]))
            number += 1
            left -= 1
        elif line.startswith("+++ "):
            path = line[4:].rstrip("\t").removeprefix("b/")
        elif hunk := re.match(r"@@ -\S+ \+(\d+)(?:,(\d+))? @@", line):
            number, left = int(hunk[1]), int(hunk[2] or 1)
    return files


def has_note(commit: str, lines: list[tuple[int, str]]) -> bool:
    """Whether one of the lines added to the release notes is an entry for the next release."""
    notes = git("show", f"{commit}:{CHANGELOG}").split("\n")
    if UNRELEASED not in notes:
        return False
    start = notes.index(UNRELEASED) + 1
    end = next((i for i in range(start, len(notes)) if notes[i].startswith("## ")), len(notes))
    return any(start < n <= end and text.strip() and text[0] != "#" for n, text in lines)


def wants_test(commit: str) -> bool:
    files = added(commit)
    if CHANGELOG not in files or not has_note(commit, files.pop(CHANGELOG)):
        return False
    tests = {path for path in files if TEST_PATH.search(path)}
    if tests - {path for path in tests if LISTS.search(path)}:
        return False
    code = [p for p in files if p not in tests and CODE.search(p) and not NOT_CODE.search(p)]
    return bool(code) and not any(
        TEST_LINE.search(text) for p in code if p.endswith(".rs") for _, text in files[p]
    )


def main() -> None:
    base = sys.argv[1] if len(sys.argv) > 1 else "origin/main"
    missing = []
    commits = git(
        "rev-list", "--reverse", "--no-merges", "--full-history", f"{base}..HEAD", "--", CHANGELOG
    )
    for commit in commits.split():
        author, message = git("show", "-s", "--format=%an%x00%B", commit).split("\0", 1)
        if author.endswith("[bot]") or REASON.search(message):
            continue
        if wants_test(commit):
            missing.append(f"  {commit[:8]} {message.splitlines()[0]}")
    if missing:
        sys.exit(
            "These commits have a release note and no test:\n"
            + "\n".join(missing)
            + "\n\nA feature or a fix has a test that fails without it. Where there can be none, the "
            "commit's message says why\nin a line `No-Test: <reason>`. Already pushed: the test "
            "comes with the next commit. CONTRIBUTING.md says which test fits."
        )


if __name__ == "__main__":
    main()
