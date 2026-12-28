<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The serverless samples are seen working on their platforms

## Problem

`examples/serverless/` builds one image and has a file each for Knative, Cloud Run, AWS Lambda and Azure
Container Apps; `doc/serverless.md` explains them, and `serverless.yml` runs the image as each file says, Lambda's
through AWS's emulator. None of the four has been seen working on the platform itself: access control, how long an
instance takes to start there, and what the platform does to a large document are untested.

## To do

- [ ] Each of the four seen working once by somebody with an account there, with the date in the guide: a letter
      converted, a caller without rights refused, a document over the limit, and how long the first answer
      took. One that nobody has tried says so, as all four do now.

## Caveats

- **A deployed sample is a server on the internet**, and whoever deploys it pays for what it is sent. The
  guide says to cap the number of instances, and every sample does.
- **Limits of other people's platforms go out of date.** Hence the dates, and links rather than prices.
- **R12 is untouched**: `service.py` listens, `grind` itself neither listens nor fetches
  (`doc/local-only.md`).
- **Trusted documents** need no sandbox, and the native binary in the same image would be faster. That is a
  line in the guide, not a second image.
- **Out of scope:** Spin, wasmCloud and `wasmtime serve`, which want a component that answers HTTP. Ours is a
  command, so that is a new program. Also queues, and events from a storage bucket.
