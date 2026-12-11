#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# retry.sh <command…>: runs the command up to three times, 30 and 60 seconds apart, for registry
# calls that fail on a timeout now and then.
set -u
for attempt in 1 2 3; do
  "$@" && exit 0
  status=$?
  [ "$attempt" = 3 ] && exit "$status"
  echo "::warning::attempt $attempt of '$*' failed ($status), retrying"
  sleep $((attempt * 30))
done
