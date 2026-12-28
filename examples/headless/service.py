#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
"""Turn uploaded documents into PDFs, each in a sandbox of its own.

  examples/headless/service.py [PORT]                             ($PORT, or 8000, when none is given)
  curl --data-binary @letter.docx -o letter.pdf http://127.0.0.1:8000/letter.docx

The document is the request's body, and the address ends in its name, of which only the extension
is used. The answer is the PDF, or a line that says what is wrong.

This is a sample and not a server to put on the internet: it answers this computer only, unless told
otherwise, and knows no users, no encryption and no queue. `examples/serverless/` runs it where the
platform in front of it knows them. What it shows is how one request is kept from everything
else: a folder of its own, no network, and a limit on size, time and memory.

In the environment, with what holds without them:

  GRIND_WASI=grind-wasi  the command that runs the sandbox
  MAX_UPLOAD=20          megabytes a document may have
  TIMEOUT=60             seconds a conversion may compute
  MEMORY=1024            megabytes it may use
  AT_ONCE=2              documents converted at the same time; one more is told to come back
  LISTEN=127.0.0.1       the address it answers on; 0.0.0.0 is every network the computer is in,
                         which is for a container with a server that knows the users in front of it
"""

import http.server
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import threading

GRIND = shutil.which(os.environ.get("GRIND_WASI", "grind-wasi"))
MAX_UPLOAD = int(os.environ.get("MAX_UPLOAD", "20")) * 1024 * 1024
TIMEOUT = os.environ.get("TIMEOUT", "60")
MEMORY = os.environ.get("MEMORY", "1024")
FREE = threading.BoundedSemaphore(int(os.environ.get("AT_ONCE", "2")))

# Which half of grind reads each kind of document. An Excel or a Word file is imported on the way.
KINDS = {
    "docx": "text",
    "odt": "text",
    "fodt": "text",
    "xlsx": "sheet",
    "ods": "sheet",
    "fods": "sheet",
}


class Refused(Exception):
    """An HTTP status, and what to say with it."""


def convert(folder: pathlib.Path, extension: str) -> bytes:
    """The PDF of `in.EXTENSION` in `folder`, which is all that grind sees."""
    # The names are ours: one from outside can look like an option, or like a path.
    command = [KINDS[extension], "export-pdf", f"in.{extension}", "out.pdf"]
    try:
        run = subprocess.run(
            [GRIND, "--timeout", TIMEOUT, "--memory", MEMORY, *command],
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

    def do_GET(self) -> None:
        """What a platform asks to learn whether the service runs."""
        if self.path == "/":
            self.send(200, "text/plain", b"POST a document here, to an address that ends in its name\n")
        else:
            self.send(404, "text/plain", b"nothing here\n")

    def do_POST(self) -> None:
        try:
            status, kind, answer = 200, "application/pdf", self.answer()
        except Refused as refused:
            status, kind, answer = refused.args[0], "text/plain", f"{refused.args[1]}\n".encode()
        except OSError as error:
            print(error, file=sys.stderr)
            status, kind, answer = 500, "text/plain", b"something went wrong here\n"
        self.send(status, kind, answer)

    def send(self, status: int, kind: str, answer: bytes) -> None:
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(answer)))
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        self.wfile.write(answer)

    def answer(self) -> bytes:
        extension = self.path.rpartition(".")[2].lower()
        if extension not in KINDS:
            raise Refused(415, "the address has to end in one of: ." + " .".join(KINDS))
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
    port = int(sys.argv[1] if len(sys.argv) > 1 else os.environ.get("PORT", "8000"))
    server = http.server.ThreadingHTTPServer((os.environ.get("LISTEN", "127.0.0.1"), port), Handler)
    # Leaving waits for the documents being converted.
    server.daemon_threads = False
    # What a platform stops a container with. The first program in one ignores it unless told.
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    print(f"http://{server.server_address[0]}:{server.server_port}/", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    server.server_close()


if __name__ == "__main__":
    main()
