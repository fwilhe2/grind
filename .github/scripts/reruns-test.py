#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for reruns.py, against a GitHub that is a list of answers."""

import contextlib
import io
import re
import subprocess
import unittest
from pathlib import Path
from unittest import mock

import reruns
from reruns import CHECKS, HUNG, MOVED, NETWORK, OWN, REFUSED, RUNNER, UNFINISHED


def run(conclusion="failure", attempt=1, name="ci", event="push", sha="new", status="completed"):
    return {
        "id": 1, "name": name, "event": event, "head_branch": "main", "head_sha": sha,
        "status": status, "conclusion": conclusion, "run_attempt": attempt, "html_url": "url",
    }


def by_hand(conclusion="failure", checks=CHECKS, **more):
    """A run of each of `checks` that no push started."""
    return [
        {**run(conclusion, name=check, event="workflow_dispatch", **more), "id": check,
         "path": reruns.path_of(check)}
        for check in checks
    ]


def cause(conclusion="failure", steps=(1,), notes=(), log=("",)):
    job = {"conclusion": conclusion, "steps": list(steps)}
    return reruns.cause(job, notes, lambda: list(log))


class Cause(unittest.TestCase):
    def test_a_job_no_runner_took(self):
        said = "The job was not acquired by Runner of type hosted even after multiple attempts"
        self.assertEqual(cause("cancelled", (), [said]), RUNNER)
        self.assertEqual(cause(steps=()), RUNNER)

    def test_a_runner_that_was_lost(self):
        said = "The hosted runner lost communication with the server."
        self.assertEqual(cause(notes=[said]), RUNNER)
        self.assertEqual(cause(log=[]), RUNNER)

    def test_the_network(self):
        for line in (
            "Error: 503 Service Unavailable",
            "error: failed to fetch: HTTP 502",
            "curl: (22) The requested URL returned error: 429",
            "warning: spurious network error (3 tries remaining)",
        ):
            self.assertEqual(cause(log=[line, "Process completed"]), NETWORK, line)

    def test_a_job_that_failed_or_hung(self):
        self.assertEqual(cause(log=["test result: FAILED. 502 passed; 1 failed"]), OWN)
        self.assertEqual(cause("cancelled", notes=["exceeded the maximum execution time of 45m"]), HUNG)

    def test_a_job_stopped_with_the_others(self):
        self.assertIsNone(cause("cancelled", ()))


class Verdict(unittest.TestCase):
    def left(self, run, causes, refused=False, sweeping=False):
        return reruns.verdict(run, set(causes), refused, "new", sweeping)

    def test_mains_runs(self):
        self.assertIsNone(self.left(run(), [RUNNER]))
        self.assertIsNone(self.left(run(), [RUNNER, NETWORK]))
        self.assertIn("by itself", self.left(run(), [RUNNER, OWN]))
        self.assertIn("moved on", self.left(run(sha="old"), [RUNNER]))
        self.assertIn("by itself", self.left(run(), [HUNG]))

    def test_what_somebody_cancelled_stays_so(self):
        cancelled = {**run("cancelled", name="Release"), "head_sha": "new"}
        self.assertIn("cancelled", self.left(cancelled, []))
        self.assertIn("cancelled", self.left(cancelled, [RUNNER, OWN]))
        self.assertIsNone(self.left(cancelled, [HUNG]))

    def test_the_sweep_goes_on_where_the_first_tries_stopped(self):
        self.assertIn("attempt 10", self.left(run(attempt=10), [RUNNER]))
        self.assertIsNone(self.left(run(attempt=10), [RUNNER], sweeping=True))
        self.assertIsNotNone(self.left(run(attempt=40), [RUNNER], sweeping=True))

    def test_a_release_is_run_again_whatever_failed_but_not_when_refused(self):
        release = run(name="Release", event="workflow_dispatch", sha="old")
        self.assertIsNone(self.left(release, [OWN]))
        self.assertIn("refused", self.left(release, [OWN], refused=True))
        late = {**release, "run_attempt": 4}
        self.assertIsNotNone(self.left(late, [OWN]))
        self.assertIsNone(self.left(late, [OWN], sweeping=True))

    def test_a_release_that_gets_no_mac_is_run_again_until_it_does(self):
        def release(attempt):
            return run(name="Release", event="workflow_dispatch", sha="old", attempt=attempt)

        self.assertIsNone(self.left(release(9), [RUNNER]))
        self.assertIn("attempt 10", self.left(release(10), [RUNNER]))
        self.assertIsNone(self.left(release(39), [RUNNER], sweeping=True))


class Checked(unittest.TestCase):
    """main's tip is `quiet`, a commit that started no checks; the newest ones ran on `new`."""

    def reran(self, act, finished=None, started=()):
        asked = []

        def api(path):
            if path == "commits/main":
                return {"sha": "quiet"}
            if path.startswith("actions/runs/"):
                return finished
            if "head_sha=quiet&event=workflow_dispatch" in path:
                return {"workflow_runs": started}
            if "release.yml" in path or "head_sha=quiet" in path:
                return {"workflow_runs": []}
            return {"workflow_runs": [run(sha="new")]}

        github = mock.patch.multiple(
            reruns,
            api=api,
            why=lambda run: ({RUNNER}, False),
            again=lambda run: asked.append(run["head_sha"]) or True,
        )
        with github, contextlib.redirect_stdout(io.StringIO()):
            act()
        return asked

    def test_a_commit_without_checks_does_not_end_the_retries(self):
        self.assertEqual(self.reran(lambda: reruns.finished(1), run(sha="new")), ["new"])
        self.assertEqual(self.reran(reruns.sweep), ["new"])

    def test_a_commit_with_checks_does(self):
        self.assertEqual(self.reran(lambda: reruns.finished(1), run(sha="old")), [])

    def test_checks_a_release_started_count_once_all_of_them_are_there(self):
        started = by_hand(sha="quiet")
        self.assertEqual(self.reran(lambda: reruns.finished(1), run(sha="new"), started), [])
        self.assertEqual(self.reran(reruns.sweep, None, started), ["quiet"] * len(CHECKS))
        self.assertEqual(self.reran(lambda: reruns.finished(1), run(sha="new"), started[1:]), ["new"])


class Checks(unittest.TestCase):
    def test_they_are_what_every_push_to_main_starts(self):
        always = []
        for file in Path(__file__).parents[1].joinpath("workflows").glob("*.yml"):
            on = re.search(r"^on:\n((?:[ #].*\n|\n)*)", file.read_text(), re.M)
            push = on and re.search(r"^  push:\n((?:    .*\n)*)", on[1], re.M)
            if push and "main" in push[1] and "paths:" not in push[1]:
                always.append(file.stem)
                self.assertIn("  workflow_dispatch:", on[1], file.name)
        self.assertEqual(sorted(always), sorted(CHECKS))


class Again(unittest.TestCase):
    def test_a_release_is_never_run_again_whole(self):
        asked = []

        def refuse(command, **_):
            asked.append("--failed" in command)
            return subprocess.CompletedProcess(command, 1, "", "no")

        with mock.patch.object(subprocess, "run", refuse):
            self.assertFalse(reruns.again(run(name="Release")))
            self.assertEqual(asked, [True])
            self.assertFalse(reruns.again(run()))
            self.assertEqual(asked, [True, True, False])


class MainPassed(unittest.TestCase):
    def play(self, polls, causes=(), heads=None, released=False, ends="success", lost=None):
        """`polls` is what each look at main's runs finds, the last one again and again. Checks
        started here end as `ends`, but for `lost`, which GitHub never lists."""
        self.now, self.reran, at = 0, [], [0]

        def look(sha):
            found = polls[min(at[0], len(polls) - 1)]
            at[0] += 1
            return found

        def sleep(seconds):
            self.now += seconds

        github = mock.patch.multiple(
            reruns,
            pushed=look,
            head=lambda: heads.pop(0) if heads else "new",
            why=lambda run: (set(causes), False),
            again=lambda run: self.reran.append(self.now) or True,
            nothing_new=lambda: released,
            start=lambda check: self.asked.append(check),
            started=lambda sha: by_hand(ends, [c for c in self.asked if c != lost]),
        )
        self.asked = []
        with github, contextlib.redirect_stdout(io.StringIO()):
            return reruns.main_passed("new", sleep=sleep, clock=lambda: self.now)

    def test_green_and_soon_green(self):
        self.assertEqual(self.play([[run("success")]]), 0)
        self.assertEqual(self.play([[run(None, status="queued")], [run("success")]]), 0)
        self.assertEqual(self.play([[], [], [run("success")]]), 0)

    def test_no_runner_is_waited_out_however_often(self):
        polls = [[run(attempt=n)] for n in range(1, 13)] + [[run("success", 13)]]
        self.assertEqual(self.play(polls, [RUNNER]), 0)
        self.assertEqual(len(self.reran), 12)

    def test_a_flaky_check_gets_two_more_tries(self):
        polls = [[run()], [run(attempt=2)], [run("success", 3)]]
        self.assertEqual(self.play(polls, [OWN]), 0)
        self.assertEqual(self.play([[run(attempt=n)] for n in (1, 2, 3)], [OWN]), REFUSED)
        self.assertEqual(len(self.reran), 2)

    def test_the_same_attempt_is_not_run_again_at_once(self):
        self.assertEqual(self.play([[run()], [run()], [run("success", 2)]], [OWN]), 0)
        self.assertEqual(len(self.reran), 1)

    def test_a_network_that_is_down_is_given_time(self):
        polls = [[run()]] + [[run(attempt=2)]] * 15 + [[run("success", 3)]]
        self.assertEqual(self.play(polls, [NETWORK]), 0)
        self.assertGreaterEqual(self.reran[1] - self.reran[0], 600)

    def test_what_ends_the_wait(self):
        self.assertEqual(self.play([[run(None, status="queued")]]), UNFINISHED)
        self.assertEqual(self.play([[run(None, status="queued")]], heads=["new", "newer"]), MOVED)

    def test_checks_the_push_did_not_start_are_started_once(self):
        self.assertEqual(self.play([[]]), 0)
        self.assertEqual(self.asked, list(CHECKS))

    def test_checks_the_push_is_about_to_start_are_not_started(self):
        self.assertEqual(self.play([[], [], [run("success")]]), 0)
        self.assertEqual(self.asked, [])

    def test_a_started_check_that_fails_still_refuses(self):
        self.assertEqual(self.play([[]], [OWN], ends="failure"), REFUSED)
        self.assertGreater(len(self.reran), 0)

    def test_one_that_never_shows_up_is_started_again_and_never_passed_over(self):
        self.assertEqual(self.play([[]], lost="artifacts"), UNFINISHED)
        self.assertGreater(self.asked.count("artifacts"), 2)
        self.assertEqual(self.asked.count("ci"), 1)

    def test_a_second_release_of_the_same_thing_is_refused(self):
        self.assertEqual(self.play([[]], released=True), REFUSED)
        self.assertEqual(self.asked, [])
        self.assertEqual(self.play([[], [run("success")]], released=True), 0)


if __name__ == "__main__":
    unittest.main()
