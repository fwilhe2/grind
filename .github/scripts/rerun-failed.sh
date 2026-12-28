#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# rerun-failed.sh: runs the failed jobs of the finished run $RUN again, or says why not
# (.github/workflows/runner-retry.yml has the rules). Wants GH_TOKEN with `actions: write`, and
# REPO, WORKFLOW, EVENT, BRANCH, SHA, ATTEMPT and CONCLUSION of that run.
set -euo pipefail
api="repos/$REPO/actions/runs/$RUN"

leave() {
  echo "not running $WORKFLOW $RUN again: $*"
  exit 0
}

# A run of an older commit would also push the newest one's out of main's concurrency group.
if [ "$EVENT" = push ] && [ "$BRANCH" = main ]; then
  head="$(gh api "repos/$REPO/commits/main" --jq .sha)"
  [ "$head" = "$SHA" ] || leave "main has moved on from ${SHA:0:7}"
fi

transient='DeadlineExceeded|context deadline exceeded|TLS handshake timeout|i/o timeout|connection reset by peer|unexpected EOF|502 Bad Gateway|503 Service Unavailable|504 Gateway Time-?out|toomanyrequests|requested URL returned error: 403|Could not resolve host'
jobs="$(gh api "$api/attempts/$ATTEMPT/jobs?per_page=100" --paginate \
  --jq '.jobs[] | select(.conclusion == "failure" or .conclusion == "cancelled")
        | [.id, (.steps | length), .name] | @tsv')"
passing=0 broken=
while IFS=$'\t' read -r job steps name; do
  [ -n "$job" ] || continue
  if gh api "repos/$REPO/check-runs/$job/annotations" --jq '.[].message' |
    grep 'not acquired by Runner' >/dev/null; then
    echo "$name got no runner"
    passing=1
  elif [ "$steps" = 0 ]; then
    echo "$name never started"
  elif log="$(curl -sfL -H "Authorization: Bearer $GH_TOKEN" \
    "$GITHUB_API_URL/repos/$REPO/actions/jobs/$job/logs" | tail -n 100)" &&
    grep -E "$transient" <<<"$log" | grep -iE 'error|fail'; then
    echo "$name failed on the network"
    passing=1
  else
    echo "$name ran and failed"
    broken+="$name, "
    [ "$name" != version ] || leave "nothing is released yet, and what refused it stands"
  fi
done <<<"$jobs"

limit=4
if [ "$WORKFLOW" = Release ]; then
  [ "$CONCLUSION" != cancelled ] || [ "$passing" = 1 ] || leave "somebody cancelled it"
  # What it builds passed on main, so a check that fails here most likely passes the next time.
  [ -n "$broken" ] || limit=10
  [ -z "$broken" ] || passing=1
elif [ -n "$broken" ]; then
  leave "${broken%, } failed by itself"
fi
[ "$passing" = 1 ] || leave "no job failed for want of a runner or on the network"
[ "$ATTEMPT" -lt "$limit" ] || leave "that was attempt $ATTEMPT"
echo "running $WORKFLOW $RUN again, after attempt $ATTEMPT"
gh run rerun "$RUN" --failed --repo "$REPO"
