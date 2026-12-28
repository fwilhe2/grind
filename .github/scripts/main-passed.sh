#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# main-passed.sh <commit>: waits for every workflow the push of <commit> ran, runs those that failed
# or were cancelled again, up to four attempts each, and fails unless all of them passed in the end.
# With DRY_RUN=true it waits for nothing and only warns. Wants GH_TOKEN with `actions: write`.
set -euo pipefail
sha=$1
declare -A asked
runs=
while :; do
  # One line per workflow: id, attempt, name, status, conclusion.
  if ! runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/runs?head_sha=$sha&event=push&per_page=100" \
    --jq '.workflow_runs[] | [.id, .run_attempt, .name, .status, .conclusion // "none"] | @tsv')"; then
    echo "GitHub did not say; asking again"
    sleep 60
    continue
  fi
  [ "${DRY_RUN:-false}" = true ] && break

  waiting=
  while IFS=$'\t' read -r id attempt name status conclusion; do
    [ -n "$id" ] || continue
    if [ "$status" != completed ]; then
      waiting+=" $name ($status)"
      continue
    fi
    case $conclusion in success | skipped | neutral) continue ;; esac
    # runner-retry.yml may have been first, or GitHub may refuse: five tries, then it counts as failed.
    asked[$id]=$((${asked[$id]:-0} + 1))
    if [ "$attempt" -lt 4 ] && [ "${asked[$id]}" -le 5 ]; then
      echo "::notice::$name: $conclusion on attempt $attempt, running it again"
      # `--failed` has nothing to run where the whole run was cancelled before its first job.
      if gh run rerun "$id" --failed --repo "$GITHUB_REPOSITORY" ||
        gh run rerun "$id" --repo "$GITHUB_REPOSITORY"; then
        asked[$id]=0
      fi
      waiting+=" $name (again)"
    fi
  done <<<"$runs"
  [ -n "$waiting" ] || break
  echo "waiting for:$waiting"
  sleep 60
done

cut -f 2- <<<"${runs:-no runs}"
failed="$(awk -F '\t' '!($4 == "completed" && $5 ~ /^(success|skipped|neutral)$/) {
  printf "%s: %s %s, ", $3, $4, $5 }' <<<"$runs")"
if [ -z "$runs" ] || [ -n "$failed" ]; then
  level=error
  if [ "${DRY_RUN:-false}" = true ]; then level=warning; fi
  [ -n "$runs" ] || failed="none ran on it"
  echo "::$level::main's ${sha:0:7} has not passed every check: ${failed%, }"
  [ "$level" = warning ]
fi
