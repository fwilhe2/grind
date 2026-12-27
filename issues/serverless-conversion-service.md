<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The conversion service runs on serverless platforms, with files to copy

## Problem

Converting an uploaded document is work for a serverless platform: it comes in bursts, keeps nothing and
costs nothing in between. `examples/headless/service.py` does the conversion, each upload in a sandbox of
its own, but it cannot be deployed:

- It listens on 127.0.0.1 only. Cloud Run and Knative require `0.0.0.0`, at the port in `$PORT`.
- It answers `GET` with 501, so a health check fails. AWS's Lambda Web Adapter waits for an answer from
  100 to 499 on `/` before it sends anything.
- There is no container image for it, and `grind-wasi` downloads the component on the first run and
  Wasmtime compiles it for about 7 s, which every new instance would pay.
- Nothing says which platform suits it, or what its limits are.

`doc/hosting.md` rules out Cloud Run and function hosts, for `grind serve`, which keeps documents. This
service keeps none, so that does not apply to it.

## Proposal

`examples/serverless/` (MIT): one Containerfile around `service.py`, and the least each platform needs to
run it. The image is a sample to build and is **not published**: grind does not stand behind a service on
the internet.

| Platform | Sample | What differs |
|---|---|---|
| Knative | a Service manifest | open source, runs on any Kubernetes; the limits are the cluster's |
| Google Cloud Run | the same manifest, or near it | 32 MiB per request over HTTP/1; files written count as memory |
| AWS Lambda | the image with the Lambda Web Adapter, and a template | 6 MB per request and answer |
| Azure Container Apps | a manifest of its own | 240 s per request |

Everything else is a table in the guide, not a file: what it runs, its limit, and whether the image fits.
To look at: OpenFaaS, Scaleway, Fly.io, Cloudflare Containers, and the WebAssembly platforms Spin and
wasmCloud.

Decisions:

1. **Listening to the outside is asked for.** `service.py` keeps 127.0.0.1 unless a variable that only the
   Containerfile sets says otherwise, so running the sample by hand stays safe.
2. **The platform's access control is on in every sample**: no unauthenticated calls on Cloud Run, IAM on the
   Lambda function URL, cluster-local on Knative, sign-in or internal ingress on Azure. The service itself
   still knows no users.
3. **The sandbox stays**, though each platform isolates its instances: one instance serves many people's
   documents, one after another or at once.
4. **The component is compiled when the image is built.** `grind-wasi` runs a `.wasm`, so either it learns to
   run a compiled one, or the image carries Wasmtime's cache. A compiled component is tied to the Wasmtime
   version and may be tied to the processor it was made on: measure that before choosing.
5. **How Lambda gets a document over its limit.** Recommended: it does not. Fetching from S3 needs AWS's
   library and credentials next to a stranger's document.

## To do

- [ ] Facts, each with its source and date in the guide: request, answer, time and memory limits, the writable
      folders and the processor types of the four platforms. For Lambda, whether a binary body is
      base64-encoded inside the 6 MB, which would leave about 4.5.
- [ ] Read the licence and terms of the Lambda Web Adapter and AWS's local emulator before either is used.
      The adapter is said to be Apache-2.0; its own licence file has not been read.
- [ ] Measure decision 4: the first answer of a new container with each way, on x64 and Arm.
- [ ] `service.py`: the variable of decision 1, `PORT`, and `GET /`, which says that it runs.
- [ ] `examples/serverless/Containerfile`: Wasmtime and the component pinned by checksum, not root, and
      working with a read-only file system but for `/tmp`.
- [ ] The Knative, Cloud Run, Lambda and Azure files, with `MEMORY`, `AT_ONCE` and `TIMEOUT` fitted to what
      each platform gives an instance.
- [ ] CI builds the image and runs it as the platforms do (`$PORT`, read-only, limited memory), with the uploads
      `.github/scripts/wasi-smoke.sh` already makes; the Lambda one through the emulator, if its terms
      allow. The manifests are checked against their schemas.
- [ ] Each of the four seen working once by somebody with an account there, with the date in the guide. One
      that nobody has tried says so.
- [ ] `doc/serverless.md`: which to choose, the table of the others, what a deployment costs to leave
      running, how to take it down. Links from `doc/headless.md` and the table in `CLAUDE.md`.
- [ ] The user guide, 9.7, via `grind text`: a pointer. `CHANGELOG.md`, *Changes*.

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
