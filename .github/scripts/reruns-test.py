#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for reruns.py, against a GitHub that is a list of answers."""

import contextlib
import io
import subprocess
import unittest
from unittest import mock

import reruns
from reruns import HUNG, MOVED, NETWORK, OWN, REFUSED, RUNNER, UNFINISHED


def run(conclusion="failure", attempt=1, name="ci", event="push", sha="new", status="completed"):
    return {
        "id": 1, "name": name, "event": event, "head_branch": "main", "head_sha": sha,
        "status": status, "conclusion": conclusion, "run_attempt": attempt, "html_url": "url",
    }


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

    def reran(self, act, finished=None):
        asked = []

        def api(path):
            if path == "commits/main":
                return {"sha": "quiet"}
            if path.startswith("actions/runs/"):
                return finished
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
    def play(self, polls, causes=(), heads=None):
        """`polls` is what each look at main's runs finds, the last one again and again."""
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
        )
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
        self.assertEqual(self.play([[]]), REFUSED)
        self.assertEqual(self.play([[run(None, status="queued")]]), UNFINISHED)
        self.assertEqual(self.play([[run(None, status="queued")]], heads=["new", "newer"]), MOVED)


if __name__ == "__main__":
    unittest.main()
