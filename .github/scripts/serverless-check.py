#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""The samples in `examples/serverless/`, run as their platforms run them.

  serverless-check.py schemas                         each file against its platform's own schema
  serverless-check.py run SERVICE_IMAGE LAMBDA_IMAGE EMULATOR
                                                      each image with a file's variables and limits;
                                                      EMULATOR is AWS's aws-lambda-rie

Wants PyYAML, and Docker, or what CONTAINER names, for `run`.
"""

import base64
import contextlib
import json
import os
import pathlib
import subprocess
import sys
import time
import urllib.error
import urllib.request

import yaml

REPO = pathlib.Path(__file__).resolve().parents[2]
SAMPLES = REPO / "examples" / "serverless"
DOCKER = os.environ.get("CONTAINER", "docker")
KNATIVE = "https://github.com/knative/serving/releases/download/knative-v1.24.2/serving-crds.yaml"
CLOUD_RUN = "https://run.googleapis.com/$discovery/rest?version=v1"
AWS = "https://schema.cloudformation.us-east-1.amazonaws.com/{}.json"
AZURE = (
    "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/main/specification/app/"
    "resource-manager/Microsoft.App/ContainerApps/stable/2026-07-01/openapi.json"
)
# What Python and the runner take beside the sandboxes, in megabytes.
BESIDE = 256


class Known(dict):
    """A CloudFormation function such as `!Ref`, whose value only AWS knows."""


yaml.SafeLoader.add_multi_constructor("!", lambda loader, tag, node: Known())


def sample(name: str) -> dict:
    return yaml.safe_load((SAMPLES / name).read_text())


# --- schemas -------------------------------------------------------------------------------------


def fetch(url: str) -> bytes:
    for wait in (2, 10, 30, None):
        try:
            with urllib.request.urlopen(url, timeout=60) as response:
                return response.read()
        except (urllib.error.URLError, TimeoutError):
            if wait is None:
                raise
            time.sleep(wait)
    raise AssertionError


def follow(schema: dict, root: dict) -> dict:
    """`schema` with its `$ref` and `allOf` read in."""
    out = dict(schema)
    parts = out.pop("allOf", [])
    if "$ref" in out:
        name = out.pop("$ref")
        found = root["schemas"][name] if "schemas" in root else root
        if "schemas" not in root:
            if not name.startswith("#/"):
                return {}
            for step in name[2:].split("/"):
                found = found[step]
        parts = [found, *parts]
    for part in parts:
        part = follow(part, root)
        out = {**part, **out, "properties": {**part.get("properties", {}), **out.get("properties", {})}}
    return out


TYPES = {"string": str, "boolean": bool, "integer": int, "number": (int, float), "object": dict, "array": list}


def faults(value: object, schema: dict, root: dict, at: str) -> list[str]:
    """What in `value` the schema does not know, by name, type or list of values."""
    schema = follow(schema, root)
    if isinstance(value, Known) or schema.get("x-kubernetes-int-or-string"):
        return []
    kinds = schema.get("type", [])
    kinds = [kinds] if isinstance(kinds, str) else kinds
    if kinds and not any(isinstance(value, TYPES[k]) for k in kinds if k in TYPES):
        return [f"{at}: {value!r} is not {' or '.join(kinds)}"]
    if "enum" in schema and value not in schema["enum"] and not schema.get("x-ms-enum", {}).get("modelAsString"):
        return [f"{at}: {value!r} is none of {schema['enum']}"]
    if isinstance(value, list):
        return [f for i, v in enumerate(value) for f in faults(v, schema.get("items", {}), root, f"{at}[{i}]")]
    if not isinstance(value, dict):
        return []
    known, rest = schema.get("properties", {}), schema.get("additionalProperties")
    out = [f"{at}: {name} is missing" for name in schema.get("required", []) if name not in value]
    for name, inner in value.items():
        if name in known:
            out += faults(inner, known[name], root, f"{at}.{name}")
        elif isinstance(rest, dict):
            out += faults(inner, rest, root, f"{at}.{name}")
        elif known:
            out.append(f"{at}: there is no {name}")
    return out


def schemas() -> list[str]:
    crds = [c for c in yaml.safe_load_all(fetch(KNATIVE)) if c]
    crd = next(c for c in crds if c["metadata"]["name"] == "services.serving.knative.dev")
    version = next(v for v in crd["spec"]["versions"] if v["name"] == "v1")
    out = faults(sample("knative.yaml"), version["schema"]["openAPIV3Schema"], {}, "knative")
    run = json.loads(fetch(CLOUD_RUN))
    out += faults(sample("cloud-run.yaml"), run["schemas"]["Service"], run, "cloud-run")
    for name, resource in sample("lambda.yaml")["Resources"].items():
        schema = json.loads(fetch(AWS.format(resource["Type"].lower().replace("::", "-"))))
        out += faults(resource["Properties"], schema, schema, f"lambda.{name}")
    azure = json.loads(fetch(AZURE))
    return out + faults(sample("azure.yaml"), azure["definitions"]["ContainerApp"], azure, "azure")


# --- running -------------------------------------------------------------------------------------


def megabytes(size: str | int) -> int:
    text = str(size)
    return int(text[:-2]) * {"Gi": 1024, "Mi": 1}[text[-2:]] if text[-1] == "i" else int(text)


def settings() -> dict[str, tuple[dict[str, str], int, int, int | None]]:
    """Of each file: the variables, the memory, the seconds a request may take, and how many
    requests an instance is given at once."""
    out = {}
    for name in ("knative", "cloud-run"):
        spec = sample(f"{name}.yaml")["spec"]["template"]["spec"]
        box = spec["containers"][0]
        env = {e["name"]: e["value"] for e in box["env"]}
        limits = megabytes(box["resources"]["limits"]["memory"])
        out[name] = (env, limits, spec["timeoutSeconds"], spec["containerConcurrency"])
    box = sample("azure.yaml")["properties"]["template"]["containers"][0]
    env = {e["name"]: e["value"] for e in box["env"]}
    out["azure"] = (env, megabytes(box["resources"]["memory"]), 240, None)
    function = sample("lambda.yaml")["Resources"]["Function"]["Properties"]
    out["lambda"] = (function["Environment"]["Variables"], function["MemorySize"], function["Timeout"], 1)
    return out


def unfit(name: str, env: dict[str, str], memory: int, seconds: int, at_once: int | None) -> list[str]:
    """Where the service's own limits do not fit into the platform's."""
    out = []
    if int(env["AT_ONCE"]) * int(env["MEMORY"]) + BESIDE > memory:
        out.append(f"{name}: {env['AT_ONCE']} × {env['MEMORY']} MB does not leave {BESIDE} of {memory}")
    if int(env["TIMEOUT"]) >= seconds:
        out.append(f"{name}: a conversion may take {env['TIMEOUT']} s, and a request {seconds}")
    if at_once is not None and int(env["AT_ONCE"]) != at_once:
        out.append(f"{name}: {at_once} requests at once, of which {env['AT_ONCE']} are taken")
    return out


@contextlib.contextmanager
def running(image: str, env: dict[str, str], memory: int, port: int, *more: str, command: tuple[str, ...] = ()):
    """The address of a container that may write to /tmp alone, under a user the image does not know."""
    # fmt: off
    started = subprocess.run(
        [DOCKER, "run", "--detach", "--read-only", "--tmpfs", "/tmp", "--user", "993:990",
         "--cap-drop", "ALL", "--memory", f"{memory}m", "--publish", f"127.0.0.1::{port}",
         *(a for k, v in env.items() for a in ("--env", f"{k}={v}")), *more, image, *command],
        check=True, capture_output=True, text=True,
    )
    # fmt: on
    name = started.stdout.strip()
    try:
        said = subprocess.run([DOCKER, "port", name, str(port)], check=True, capture_output=True, text=True)
        yield f"http://{said.stdout.split()[0]}", name
    except BaseException:
        subprocess.run([DOCKER, "logs", name])
        raise
    finally:
        subprocess.run([DOCKER, "rm", "--force", name], check=True, capture_output=True)


def ask(url: str, body: bytes | None = None) -> tuple[int, bytes]:
    try:
        with urllib.request.urlopen(url, body, timeout=120) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


def wait(url: str) -> float:
    started = time.monotonic()
    while time.monotonic() - started < 30:
        with contextlib.suppress(OSError):
            if ask(url)[0] < 500:
                return time.monotonic() - started
        time.sleep(0.05)
    raise SystemExit(f"{url} does not answer")


def documents() -> list[tuple[str, bytes, int]]:
    letter = (REPO / "docx/tests/data/generated.docx").read_bytes()
    return [
        ("letter.docx", letter, 200),
        ("list.fodt", (REPO / "text/tests/data/numbered-list.fodt").read_bytes(), 200),
        ("damaged.docx", letter[:900], 422),
        ("letter.exe", letter, 415),
    ]


def judge(name: str, document: str, want: int, got: int, answer: bytes) -> list[str]:
    if got != want or (want == 200) != answer.startswith(b"%PDF-"):
        return [f"{name}: {document}: {got}, not {want}: {answer[:200]!r}"]
    return []


def serve(name: str, image: str, env: dict[str, str], memory: int) -> list[str]:
    # Not the port the image has by itself, for a platform names its own.
    with running(image, {**env, "PORT": "9000"}, memory, 9000) as (url, container):
        ready = wait(f"{url}/")
        out = []
        for document, body, want in documents():
            started = time.monotonic()
            out += judge(name, document, want, *ask(f"{url}/{document}", body))
            if document == "letter.docx":
                print(f"{name}: ready after {ready:.2f} s, first letter {time.monotonic() - started:.2f} s")
        started = time.monotonic()
        subprocess.run([DOCKER, "stop", "--time", "20", container], check=True, capture_output=True)
        if time.monotonic() - started > 10:
            out.append(f"{name}: does not stop when it is asked to")
        return out


def event(path: str, body: bytes) -> bytes:
    """A request as a function URL hands it to Lambda."""
    http = {"method": "POST", "path": path, "protocol": "HTTP/1.1", "sourceIp": "127.0.0.1", "userAgent": "check"}
    context = {"accountId": "1", "apiId": "x", "domainName": "x", "domainPrefix": "x", "http": http}
    context |= {"requestId": "x", "routeKey": "$default", "stage": "$default"}
    context |= {"time": "01/Jan/2026:00:00:00 +0000", "timeEpoch": 1767225600000}
    request = {"version": "2.0", "routeKey": "$default", "rawPath": path, "rawQueryString": ""}
    request |= {"headers": {"content-length": str(len(body)), "content-type": "application/octet-stream"}}
    request |= {"requestContext": context, "body": base64.b64encode(body).decode(), "isBase64Encoded": True}
    return json.dumps(request).encode()


def invoke(image: str, emulator: str, env: dict[str, str], memory: int) -> list[str]:
    mount = f"{pathlib.Path(emulator).resolve()}:/emulator:ro"
    mount += ",z" if DOCKER == "podman" else ""
    more = ("--volume", mount, "--entrypoint", "/emulator")
    out = []
    with running(image, env, memory, 8080, *more, command=("/app/service.py",)) as (url, _):
        wait(f"{url}/")
        for document, body, want in documents():
            started = time.monotonic()
            _, answer = ask(f"{url}/2015-03-31/functions/function/invocations", event(f"/{document}", body))
            # A streamed answer is its status and headers in JSON, eight zeros, and the body.
            head, _, rest = answer.partition(b"\0" * 8)
            try:
                status = json.loads(head)["statusCode"]
            except (ValueError, KeyError):
                status = 0
                rest = answer
            out += judge("lambda", document, want, status, rest)
            if document == "letter.docx":
                print(f"lambda: starting and the first letter {time.monotonic() - started:.2f} s")
    return out


def main() -> None:
    match sys.argv[1:]:
        case ["schemas"]:
            wrong = schemas()
        case ["run", service, function, emulator]:
            wrong = []
            for name, (env, memory, seconds, at_once) in settings().items():
                wrong += unfit(name, env, memory, seconds, at_once)
                if name == "lambda":
                    wrong += invoke(function, emulator, env, memory)
                else:
                    wrong += serve(name, service, env, memory)
        case _:
            sys.exit(__doc__)
    for fault in wrong:
        print(f"::error::{fault}")
    if wrong:
        sys.exit(1)
    print("serverless: all checks passed")


if __name__ == "__main__":
    main()
