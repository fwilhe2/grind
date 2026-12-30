#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Decides whether a failed run is run again (doc/releasing.md, "When GitHub has a bad day").

  reruns.py finished RUN      a run has ended: run it again, or say why not (runner-retry.yml)
  reruns.py sweep             the same, for main's newest checks and the newest release (hourly)
  reruns.py main-passed SHA   wait until main's checks have passed, starting them where the push
                              did not and running failed ones again (release.yml); see the exit
                              codes below

Wants `gh`, GH_TOKEN with `actions: write`, and GITHUB_REPOSITORY. reruns-test.py tests it.
"""

import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timedelta, timezone

REPO = os.environ.get("GITHUB_REPOSITORY", "")
PASSED = ("success", "skipped", "neutral")
# The workflows every push to main starts, by file: a release starts them itself on a commit whose
# push started none, as `[no ci]` does. reruns-test.py holds the list against the workflows.
CHECKS = ("artifacts", "ci", "container", "deny", "gtk", "macos", "win32")

# main-passed's exit codes: main is red and stays so, main has a newer commit, and GitHub did not
# get there in time. Only the first is a refusal; runner-retry.yml takes the last up again.
REFUSED, MOVED, UNFINISHED = 1, 3, 4
# The title of the annotation that says a release was refused for a reason waiting does not mend.
REFUSAL = "Release refused"

# Why a job failed: no runner took it or its runner was lost, the network, its time limit, or the job
# itself.
RUNNER, NETWORK, HUNG, OWN = "no runner", "the network", "its time limit", "the job itself"

# GitHub allows 50 attempts of a run. The hourly sweep goes on where the first ones gave up.
ATTEMPTS = 40
AT_ONCE = 10
# A release failing by itself builds what passed on main, so it is most likely an outage unnamed.
RELEASE_AT_ONCE = 4
RELEASE_ATTEMPTS = 16

LOST = re.compile(
    r"not acquired by Runner|lost communication with the server|received a shutdown signal"
    r"|runner has been (lost|terminated)|internal error occurred|Failed to queue|Job setup failed",
    re.I,
)
TRANSIENT = re.compile(
    r"DeadlineExceeded|deadline exceeded|handshake timeout|i/o timeout|connection (reset|refused)"
    r"|(connection|operation|request) timed out|unexpected EOF|early EOF|toomanyrequests|rate limit"
    r"|50[0234] (Internal Server Error|Bad Gateway|Service Unavailable|Gateway Time-?out)"
    r"|HTTP(/[\d.]+)? 5\d\d|status( code)?:? 5\d\d|returned error: (403|429|5\d\d)"
    r"|Could not resolve host|spurious network error|failure in name resolution",
    re.I,
)


def gh(*args, tries=5):
    """What `gh` prints, asked again while GitHub does not answer."""
    for attempt in range(1, tries + 1):
        done = subprocess.run(["gh", *args], capture_output=True, text=True, errors="replace")
        if done.returncode == 0:
            return done.stdout
        if "HTTP 404" in done.stderr or "HTTP 410" in done.stderr:
            return ""
        print(f"gh {' '.join(args[:2])}: {done.stderr.strip()}", flush=True)
        if attempt < tries:
            time.sleep(20 * attempt)
    raise ConnectionError("GitHub does not answer")


def api(path):
    return json.loads(gh("api", f"repos/{REPO}/{path}") or "{}")


def log_of(job):
    """The job's log, by lines, or none where it left none. Not with `gh`, which prints no colours."""
    ask = urllib.request.Request(f"https://api.github.com/repos/{REPO}/actions/jobs/{job}/logs")
    # The log is somewhere else, where the token has no business.
    ask.add_unredirected_header("Authorization", f"Bearer {os.environ['GH_TOKEN']}")
    for attempt in range(1, 6):
        try:
            with urllib.request.urlopen(ask, timeout=60) as answer:
                return answer.read().decode(errors="replace").splitlines()
        except urllib.error.HTTPError as error:
            if error.code in (404, 410):
                return []
            print(f"the log of {job}: {error}", flush=True)
        except OSError as error:
            print(f"the log of {job}: {error}", flush=True)
        time.sleep(10 * attempt)
    raise ConnectionError("GitHub does not answer")


def cause(job, annotations, log):
    """Why `job` failed, or None for one that only stopped because something else did.

    `log` is asked for its last lines only when nothing else says."""
    if any(LOST.search(text) for text in annotations):
        return RUNNER
    if any("maximum execution time" in text for text in annotations):
        return HUNG
    if job["conclusion"] == "cancelled":
        return None
    if not job["steps"]:
        return RUNNER
    lines = log()
    if not lines:
        return RUNNER  # A runner that died took its log with it.
    for line in lines[-100:]:
        if TRANSIENT.search(line) and re.search("error|fail|warn", line, re.I):
            return NETWORK
    return OWN


def why(run):
    """The causes of a finished run's failure, and whether a release said it was refused."""
    jobs, page = [], 1
    while True:
        found = api(
            f"actions/runs/{run['id']}/attempts/{run['run_attempt']}/jobs?per_page=100&page={page}"
        ).get("jobs", [])
        jobs += found
        if len(found) < 100:
            break
        page += 1
    causes, refused = set(), False
    for job in jobs:
        if job["conclusion"] in (*PASSED, None):
            continue
        notes = api(f"check-runs/{job['id']}/annotations") or []
        refused |= any(note.get("title") == REFUSAL for note in notes)
        found = cause(
            job,
            [note.get("message") or "" for note in notes],
            lambda job=job: log_of(job["id"]),
        )
        print(f"  {job['name']}: {found or 'stopped with the others'}", flush=True)
        if found:
            causes.add(found)
    if not causes and run["conclusion"] == "failure":
        causes.add(RUNNER if jobs else OWN)
    if run["conclusion"] == "startup_failure":
        causes.add(OWN)
    return causes, refused


def verdict(run, causes, refused, main, sweeping):
    """Why this run is left alone, or None to run it again."""
    release = run["name"] == "Release"
    if run["event"] == "push" and run["head_branch"] == "main" and run["head_sha"] != main:
        return "main has moved on"
    if refused:
        return "the release was refused"
    # A run that got no runner ends as a failure, so this one is a person's doing.
    if not causes or (run["conclusion"] == "cancelled" and HUNG not in causes):
        return "somebody cancelled it"
    own = not causes <= {RUNNER, NETWORK}
    if own and not release:
        return "a job failed by itself"
    if own:
        limit = RELEASE_ATTEMPTS if sweeping else RELEASE_AT_ONCE
    else:
        limit = ATTEMPTS if sweeping else AT_ONCE
    if run["run_attempt"] >= limit:
        return f"that was attempt {run['run_attempt']}"
    return None


def again(run):
    """Run the failed jobs again; False when GitHub will not, as when they already run."""
    # A run cancelled before its first job has no failed ones, so all of it is run. Never a release:
    # its `version` job done again would release the next version.
    for more in [["--failed"]] if run["name"] == "Release" else [["--failed"], []]:
        done = subprocess.run(
            ["gh", "run", "rerun", str(run["id"]), *more, "--repo", REPO],
            capture_output=True,
            text=True,
        )
        if done.returncode == 0:
            return True
        print(f"  {done.stderr.strip()}", flush=True)
    return False


def head():
    return api("commits/main")["sha"]


def checked():
    """The commit main's newest checks ran on: `[no ci]` or a release's own push starts none."""
    tip = head()
    if not missing(started(tip)):
        return tip
    found = api("actions/runs?event=push&branch=main&per_page=1").get("workflow_runs", [])
    return found[0]["head_sha"] if found else tip


def look(run, main, sweeping):
    if run["status"] != "completed" or run["conclusion"] in PASSED:
        return
    print(f"{run['name']} {run['id']}, attempt {run['run_attempt']}: {run['conclusion']}", flush=True)
    causes, refused = why(run)
    left = verdict(run, causes, refused, main, sweeping)
    if left:
        print(f"  left alone: {left}")
    elif again(run):
        print("  running it again")


def finished(run):
    look(api(f"actions/runs/{run}"), checked(), False)


def pushed(sha):
    found = api(f"actions/runs?head_sha={sha}&event=push&branch=main&per_page=100")
    return found.get("workflow_runs", [])


def started(sha):
    """The newest run of each of CHECKS that was started on `sha` by hand or by a release."""
    found = api(f"actions/runs?head_sha={sha}&event=workflow_dispatch&branch=main&per_page=100")
    newest = {}
    for run in found.get("workflow_runs", []):
        newest.setdefault(run["path"], run)
    return [newest[path] for path in map(path_of, CHECKS) if path in newest]


def path_of(check):
    return f".github/workflows/{check}.yml"


def missing(runs):
    """Those of CHECKS that `runs` has no run of."""
    have = {run["path"] for run in runs}
    return [check for check in CHECKS if path_of(check) not in have]


def start(check):
    # One of the two events GITHUB_TOKEN may start a workflow with.
    gh("workflow", "run", f"{check}.yml", "--ref", "main", "--repo", REPO)


def nothing_new():
    """Whether main's tip is the commit the last release left there."""
    message = api("commits/main")["commit"]["message"]
    return re.fullmatch(r"Start \S+-dev", message.strip()) is not None


def sweep():
    main = checked()
    runs = pushed(main) or started(main)
    newest = api("actions/workflows/release.yml/runs?per_page=1").get("workflow_runs", [])
    week = datetime.now(timezone.utc) - timedelta(days=7)
    runs += [r for r in newest if datetime.fromisoformat(r["created_at"]) > week]
    for run in runs:
        look(run, main, True)


def say(level, text, title=""):
    print(f"::{level}{f' title={title}' if title else ''}::{text}", flush=True)


def main_passed(sha, dry_run=False, minutes=280, sleep=time.sleep, clock=time.monotonic):
    end = clock() + minutes * 60
    empty = 0
    asked = {}  # how often each run was run again here, by cause
    not_before = {}
    if dry_run:
        runs = pushed(sha)
        by_hand = [] if runs else started(sha)
        red = [f"{r['name']}: {r['conclusion'] or r['status']}" for r in runs or by_hand
               if r["conclusion"] not in PASSED]
        red += [] if runs else [f"{check}: never ran" for check in missing(by_hand)]
        if red:
            say("warning", f"main's {sha[:7]} has not passed every check: {', '.join(red)}")
        return 0
    while True:
        waiting = []
        try:
            if head() != sha:
                say("notice", f"main has moved on from {sha[:7]}")
                return MOVED
            runs = pushed(sha)
            if not runs:
                # GitHub takes a moment to start what a push starts, and to list what is started here.
                empty += 1
                if empty > 5 and nothing_new():
                    say("error", "nothing was pushed to main since the last release", REFUSAL)
                    return REFUSED
                runs = started(sha)
                for check in missing(runs):
                    waiting.append(f"{check} (to start)")
                    if empty > 5 and clock() >= not_before.get(check, 0):
                        not_before[check] = clock() + 600
                        start(check)
                        say("notice", f"{check} never ran on main's {sha[:7]}, starting it")
            for run in runs:
                name = run["name"]
                if run["status"] != "completed":
                    waiting.append(f"{name} ({run['status']})")
                    continue
                if run["conclusion"] in PASSED:
                    continue
                waiting.append(f"{name} (again)")
                # One attempt is looked at once: the list lags behind a rerun.
                key = (run["id"], run["run_attempt"])
                if clock() < not_before.get(key, 0):
                    continue
                causes, _ = why(run)
                kind = OWN
                if causes and causes <= {RUNNER, NETWORK}:
                    kind = NETWORK if NETWORK in causes else RUNNER
                tries = asked.setdefault((run["id"], kind), 0)
                if kind == OWN and tries >= 2:
                    say("error", f"{name} fails on main's {sha[:7]}, run again twice: "
                        f"{run['html_url']}", REFUSAL)
                    return REFUSED
                if run["run_attempt"] >= ATTEMPTS or (kind == NETWORK and tries >= 8):
                    say("warning", f"{name}: GitHub does not get it done")
                    return UNFINISHED
                # A network that is down is given time.
                if kind == NETWORK and tries and key not in not_before:
                    not_before[key] = clock() + 600
                    continue
                if again(run):
                    say("notice", f"{name}: {run['conclusion']} on attempt {run['run_attempt']} "
                        f"({', '.join(sorted(causes)) or 'cancelled'}), running it again")
                    asked[run["id"], kind] = tries + 1
                not_before[key] = clock() + 300
        except (ConnectionError, KeyError, ValueError) as trouble:
            waiting.append(f"GitHub ({trouble})")
        if not waiting:
            print("every check passed")
            return 0
        if clock() > end:
            say("warning", f"after {minutes} minutes still waiting for {', '.join(waiting)}")
            return UNFINISHED
        print(f"waiting for {', '.join(waiting)}", flush=True)
        sleep(60)


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["finished", run]:
            finished(run)
        case ["sweep"]:
            sweep()
        case ["main-passed", sha]:
            sys.exit(main_passed(sha, os.environ.get("DRY_RUN") == "true"))
        case _:
            sys.exit(__doc__)
