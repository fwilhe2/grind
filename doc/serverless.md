<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Converting documents on a serverless platform

Documents that people upload come in bursts, and nothing has to be kept between them. A serverless
platform starts a program when a request comes and stops paying for it afterwards, so it fits. The samples in
[`examples/serverless/`](../examples/serverless/) put the service of [`headless.md`](headless.md) into
a container image and run it on four platforms: a document in, its PDF out, each in a sandbox of its own.

They are samples to copy, under the MIT licence, and **you run what you deploy**: the image is not published, and
grind offers no such service. `grind serve`, which keeps documents, is something else ([`hosting.md`](hosting.md)).

**None of the four has been tried with an account yet.** CI builds the image and runs it with each file's
variables and memory, with Lambda's through AWS's emulator, and checks each file against the platform's
published schema (`.github/scripts/serverless-check.py`). What only the platform itself can show, such as its access
control, is untested.

## Which one

The one you already use. If you have none of them, Cloud Run takes the fewest steps, and Knative
runs on your own Kubernetes.

| | [Knative](../examples/serverless/knative.yaml) | [Google Cloud Run](../examples/serverless/cloud-run.yaml) | [AWS Lambda](../examples/serverless/lambda.yaml) | [Azure Container Apps](../examples/serverless/azure.yaml) |
|---|---|---|---|---|
| Largest document | 20 MB, the service's limit | 20 MB, the service's; the platform takes 32 MiB | **4 MB**: 6 MB, in which it is a third larger | 20 MB, the service's |
| Largest PDF | the cluster's limit | **32 MiB** | 200 MB, streamed | none stated |
| Longest request | 600 s, unless the cluster says otherwise | 60 min | 30 min | 240 s |
| Files | a folder of 512 MiB | 256 MiB, of the instance's memory | 512 MB in `/tmp`, read-only elsewhere | 4 GiB for one processor |
| Processor | the cluster's | x86-64 | x86-64 or Arm, one to an image | x86-64 |
| Who can reach it | the same cluster | who you make an invoker | who may invoke it, by a signed request | other apps of the same environment |
| Documents at once | 2 an instance, more wait | 2 an instance, more wait | 1 an instance, more are refused | 2 an instance, more are refused |

Looked up on 2026-12-28; these change, so look again before relying on one:
[Knative 1.24](https://github.com/knative/serving/releases/tag/knative-v1.24.2) (its default configuration), Cloud Run's
[quotas](https://docs.cloud.google.com/run/quotas) and
[container contract](https://docs.cloud.google.com/run/docs/container-contract), Lambda's
[quotas](https://docs.aws.amazon.com/lambda/latest/dg/gettingstarted-limits.html) and
[function URLs](https://docs.aws.amazon.com/lambda/latest/dg/urls-invocation.html) (a binary document is base64-encoded),
Azure's [ingress](https://learn.microsoft.com/en-us/azure/container-apps/ingress-overview),
[containers](https://learn.microsoft.com/en-us/azure/container-apps/containers) and
[storage](https://learn.microsoft.com/en-us/azure/container-apps/storage-mounts).

A small workbook can make a large PDF: one of 3.9 MB and 500,000 cells became 1,887 pages and 77 MB.

## The image

From a checkout of grind:

```sh
docker build -f examples/serverless/Containerfile -t grind-service .
docker run --rm -p 127.0.0.1:8080:8080 --read-only --tmpfs /tmp grind-service
curl --data-binary @letter.docx -o letter.pdf http://127.0.0.1:8080/letter.docx
```

It holds Python, Wasmtime, `grind` as a component ([`wasi.md`](wasi.md)) and the service, 280 MB in all. It runs
under any user and writes to `/tmp` alone. The versions and checksums of `grind` and Wasmtime are at the top of the
Containerfile, and moving them is up to you.

**It listens to everybody who can reach it** and knows no users, unlike the service run by hand. Never give it an
address on the internet without the platform's access control in front.

The component is compiled while the image is built, for every processor of its kind, so a new instance has nothing to
compile. Measured on 2026-12-28 on an i7-1165G7, with `grind` 0.11.0 and Wasmtime 52.0.1, for a letter of one page:

| | |
|---|---|
| A new container, until it answers | 0.1 s |
| The letter, `.docx` to PDF, the first one as well | 0.11 s, of which `grind` takes 0.02 s |
| The same if each instance compiled the component first | 9 s more on eight threads, longer on the one or two an instance has |
| The same with Wasmtime's cache in the image | 0.5 s more, each time |

What a platform adds before the container starts is not in there.

**If you trust the documents** you need no sandbox: the native `grind` from `ghcr.io/fwilhe2/grind` does the
same in less memory.

## Deploying it

Each file says at its top which command takes it and what to put in. Push the image to a registry that the platform
reads first. Every file caps the number of instances at five; that is the most a flood of documents can cost you, so
change it knowingly.

**Knative.** `kubectl apply -f knative.yaml`. The service has an address inside the cluster only. To offer it to
others, put something in front that knows who they are.

**Google Cloud Run.** `gcloud run services replace cloud-run.yaml --region REGION`. Give the people or
programs that may use it the role *Cloud Run Invoker*. They call it with a token:

```sh
curl -H "Authorization: Bearer $(gcloud auth print-identity-token)" --data-binary @letter.docx -o letter.pdf "$URL/letter.docx"
```

**AWS Lambda.** Build with `--target lambda`, which adds the
[Lambda Web Adapter](https://github.com/aws/aws-lambda-web-adapter) (Apache-2.0), for one processor, and with
`--provenance=false` where Docker would otherwise push an index, which Lambda does not take. Push it to ECR in the
same region and deploy `lambda.yaml` with CloudFormation. Requests are signed, which curl can do:

```sh
curl --aws-sigv4 "aws:amz:$REGION:lambda" --user "$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY" \
    -H 'Content-Type: application/octet-stream' --data-binary @letter.docx -o letter.pdf "${URL}letter.docx"
```

With temporary credentials, add `-H "x-amz-security-token: $AWS_SESSION_TOKEN"`. The cap on instances is a
reservation, and Lambda keeps 100 unreserved for the account's other functions. A new account may have fewer
than that; then take `ReservedConcurrentExecutions` out and set a budget alarm instead. A
document over the limit has to go another way: the sample does not fetch from S3, since that would put credentials next
to a stranger's document.

**Azure Container Apps.** Needs an environment and a registry; `az containerapp create … --yaml azure.yaml`. For an
image in a private registry, say in the file which one and give the app's identity the role *AcrPull*. To let people
in from outside, turn on `external` only together with the platform's
[sign-in](https://learn.microsoft.com/en-us/azure/container-apps/authentication).

## Leaving it running, and taking it down

All four files let the number of instances fall to zero, so a service nobody calls costs little more than the storage of
its image and logs. On Knative the cluster itself costs what it costs. Prices are the platforms' to
say: [Cloud Run](https://cloud.google.com/run/pricing), [Lambda](https://aws.amazon.com/lambda/pricing/),
[Container Apps](https://azure.microsoft.com/en-us/pricing/details/container-apps/).

```sh
kubectl delete -f knative.yaml
gcloud run services delete grind-service --region REGION
aws cloudformation delete-stack --stack-name grind-service
az containerapp delete --name grind-service --resource-group GROUP
```

The image stays in your registry until you delete it there.

## Others

The image is an ordinary one that answers HTTP at `$PORT`, so it should run wherever such images do. These have no
file here and nobody has tried them:

| Platform | What it asks for |
|---|---|
| [OpenFaaS](https://docs.openfaas.com/reference/workloads/) | port 8080, and health checks at paths this service does not answer, which its watchdog can answer instead |
| [Scaleway Serverless Containers](https://www.scaleway.com/en/docs/serverless-containers/reference-content/containers-limitations/) | an x86-64 image; up to 12 GB of memory and 60 minutes a request |
| [Fly.io](https://fly.io/docs/launch/autostop-autostart/) | machines made beforehand, which its proxy starts and stops; Flycast keeps the address private |
| [Cloudflare Containers](https://developers.cloudflare.com/containers/platform/limits/) | a Worker in front that passes the request on; `standard-1` has 4 GiB |

Spin, wasmCloud and `wasmtime serve` run components that answer HTTP themselves. `grind`'s is a command, so it does
not run there.
