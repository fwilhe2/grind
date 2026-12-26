#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
"""Turn uploaded documents into PDFs, each in a sandbox of its own.

  examples/headless/service.py [PORT]                             (8000 when none is given)
  curl --data-binary @letter.docx -o letter.pdf http://127.0.0.1:8000/letter.docx

The document is the request's body, and the address ends in its name, of which only the extension
is used. The answer is the PDF, or a line that says what is wrong.

This is a sample and not a server to put on the internet: it answers this computer only, and knows
no users, no encryption and no queue. What it shows is how one request is kept from everything
else: a folder of its own, no network, and a limit on size, time and memory.

In the environment, with what holds without them:

  GRIND_WASI=grind-wasi  the command that runs the sandbox
  MAX_UPLOAD=20          megabytes a document may have
  TIMEOUT=60             seconds a step may compute
  MEMORY=1024            megabytes it may use
  AT_ONCE=2              documents converted at the same time; one more is told to come back
"""

import http.server
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading

GRIND = shutil.which(os.environ.get("GRIND_WASI", "grind-wasi"))
MAX_UPLOAD = int(os.environ.get("MAX_UPLOAD", "20")) * 1024 * 1024
TIMEOUT = os.environ.get("TIMEOUT", "60")
MEMORY = os.environ.get("MEMORY", "1024")
FREE = threading.BoundedSemaphore(int(os.environ.get("AT_ONCE", "2")))

# What grind is told for each kind of document. The names are ours: one from outside can look like an
# option, or like a path.
STEPS = {
    "docx": [["text", "import", "in.docx", "out.fodt"], ["text", "export-pdf", "out.fodt", "out.pdf"]],
    "xlsx": [["sheet", "import", "in.xlsx", "out.fods"], ["sheet", "export-pdf", "out.fods", "out.pdf"]],
    "odt": [["text", "export-pdf", "in.odt", "out.pdf"]],
    "fodt": [["text", "export-pdf", "in.fodt", "out.pdf"]],
    "ods": [["sheet", "export-pdf", "in.ods", "out.pdf"]],
    "fods": [["sheet", "export-pdf", "in.fods", "out.pdf"]],
}


class Refused(Exception):
    """An HTTP status, and what to say with it."""


def convert(folder: pathlib.Path, extension: str) -> bytes:
    """The PDF of `in.EXTENSION` in `folder`, which is all that grind sees."""
    for step in STEPS[extension]:
        try:
            run = subprocess.run(
                [GRIND, "--timeout", TIMEOUT, "--memory", MEMORY, *step],
                cwd=folder,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                # `--timeout` counts what grind computes. This is for everything else, the first run's
                # download and compilation included.
                timeout=float(TIMEOUT) + 120,
            )
        except subprocess.TimeoutExpired:
            raise Refused(504, "the conversion took too long") from None
        if run.returncode == 125:
            print(run.stderr.decode(errors="replace"), file=sys.stderr)
            raise Refused(500, "the converter did not start")
        if run.returncode == 134:
            raise Refused(422, "the document needs more time or memory than it may have")
        if run.returncode != 0:
            raise Refused(422, "the document cannot be converted")
    # Whatever ran in the sandbox wrote this file, so a link in its place is not followed.
    with open(os.open(folder / "out.pdf", os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)), "rb") as pdf:
        return pdf.read()


class Handler(http.server.BaseHTTPRequestHandler):
    # Seconds a client may keep a request waiting for its next bytes.
    timeout = 30

    def do_POST(self) -> None:
        try:
            status, kind, answer = 200, "application/pdf", self.answer()
        except Refused as refused:
            status, kind, answer = refused.args[0], "text/plain", f"{refused.args[1]}\n".encode()
        except OSError as error:
            print(error, file=sys.stderr)
            status, kind, answer = 500, "text/plain", b"something went wrong here\n"
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(answer)))
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        self.wfile.write(answer)

    def answer(self) -> bytes:
        extension = self.path.rpartition(".")[2].lower()
        if extension not in STEPS:
            raise Refused(415, "the address has to end in one of: ." + " .".join(STEPS))
        length = self.headers.get("Content-Length", "")
        if not (length.isascii() and length.isdigit()):
            raise Refused(411, "say how long the document is")
        if int(length) > MAX_UPLOAD:
            raise Refused(413, f"a document may have {MAX_UPLOAD // 1024 // 1024} MB")
        if not FREE.acquire(blocking=False):
            raise Refused(503, "busy; try again in a moment")
        try:
            with tempfile.TemporaryDirectory(prefix="grind-") as folder:
                document = pathlib.Path(folder, f"in.{extension}")
                document.write_bytes(self.rfile.read(int(length)))
                if document.stat().st_size != int(length):
                    raise Refused(400, "the document ended early")
                return convert(pathlib.Path(folder), extension)
        finally:
            FREE.release()


def main() -> None:
    if GRIND is None:
        sys.exit("grind-wasi is not on PATH")
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8000
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"http://127.0.0.1:{server.server_port}/", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
