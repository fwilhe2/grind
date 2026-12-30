<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A release outlasts a shortage of runners without holding everything else

## Problem

0.12.0 (run 52791502002, 2026-12-30) came out by itself, but took six attempts. What happened, in UTC:

| When | What |
|---|---|
| 16:27 | started, waited 26 minutes for main's checks, as it should |
| 16:53 | tagged; every build started |
| 17:07 | everything but the Mac built; the images already pushed as `latest` |
| 17:08 to 18:10 | five times no hosted Mac took `artifacts / macos` within about 15 minutes; *Runner retry* ran it again each time, within half a minute |
| 18:15 | the sixth attempt got a Mac, and needed 38 minutes |
| 18:56 | published, two hours after the tag |

It exposed four weak spots:

1. **The hourly sweep is not hourly.** GitHub started `runner-retry.yml`'s schedule 6 times between
   2026-12-29 02:00 and 2026-12-30 15:19, up to 8 hours apart, and never while this release was running.
   Everything beyond the first tries counts on it.
2. **The first tries last about two and a half hours.** Ten attempts of 15 minutes without a Mac use them up
   (`AT_ONCE` in `.github/scripts/reruns.py`). After that only the sweep is left, so a longer shortage means
   waiting for hours.
3. **`latest` is moved before the release is out.** The `images` job needs only `version`. Had the Mac never come,
   `latest` would name a version nobody can find a release for.
4. **One missing Mac holds everything.** Forty-odd files for Linux and Windows were ready at 17:07 and waited for the Mac's.

Main's checks want a hosted Mac too, so a release needs one twice, shortly after each other.

## Proposal

- Go on trying at once for as long as there is no runner. No runner costs nothing, and GitHub allows 50 attempts of
  a run. The limit of 10 stays for the network.
- Do not call the sweep hourly in `doc/releasing.md`: say what GitHub really does. A sweep could also be started
  by every push's *Runner retry* run, which does start reliably.
- Push the images under their version as now, and move `latest` in a job that needs `publish`.
- Decide whether a release may be published without the Mac files and get them added when they are built. For: Linux
  and Windows do not wait. Against: the release notes link to files that are not there yet, and published files are
  attested in one go. If the first point is done, waiting may be good enough.

## To do

- [ ] `reruns.py`: no runner is tried again at once up to a higher limit, with a case in `reruns-test.py`.
- [ ] `latest` is moved only once the release is published, for the CLI's images and the browser's.
- [ ] `doc/releasing.md`, *When main is red, or GitHub has a bad day*, says how often the sweep really comes.
- [ ] The decision on publishing without the Mac, and what follows from it.
- [ ] A release through a shortage again, or a dry run, to see it.
