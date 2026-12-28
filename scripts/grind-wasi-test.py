#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/grind-wasi-test.py — what `grind-wasi` decides before it starts Wasmtime, with no network.
# `.github/scripts/wasi-smoke.sh` runs a component through it.

import contextlib
import hashlib
import importlib.machinery
import importlib.util
import io
import os
import pathlib
import sys
import tempfile
import time
import unittest
import urllib.error
from unittest import mock

PATH = pathlib.Path(__file__).resolve().parent / "grind-wasi"
sys.dont_write_bytecode = True
loader = importlib.machinery.SourceFileLoader("grind_wasi", str(PATH))
wrapper = importlib.util.module_from_spec(importlib.util.spec_from_loader("grind_wasi", loader))
sys.modules["grind_wasi"] = wrapper
loader.exec_module(wrapper)


class Arguments(unittest.TestCase):
    def test_options_end_at_the_first_argument_that_is_none(self):
        options, rest = wrapper.split(["-v", "a:/a", "--no-cwd", "info", "--home", "x", "-e", "y"])
        self.assertEqual((options.volumes, options.cwd, options.home), (["a:/a"], False, None))
        self.assertEqual(rest, ["info", "--home", "x", "-e", "y"])
        self.assertEqual(wrapper.split(["--format", "json", "info"])[1], ["--format", "json", "info"])

    def test_two_dashes_end_them_and_later_ones_are_grinds(self):
        self.assertEqual(wrapper.split(["-e", "A=1", "--", "--help"])[1], ["--help"])
        self.assertEqual(wrapper.split(["calc", "--", "-1"])[1], ["calc", "--", "-1"])

    def test_a_value_may_follow_an_equals_sign(self):
        options, rest = wrapper.split(["--version=v1.2.3", "--env=A=b", "info"])
        self.assertEqual((options.version, options.env, rest), ("v1.2.3", ["A=b"], ["info"]))

    def test_version_alone_asks_grind(self):
        options, rest = wrapper.split(["--no-cwd", "--version"])
        self.assertEqual((options.version, rest), (None, ["--version"]))

    def test_an_option_without_its_value(self):
        with self.assertRaisesRegex(wrapper.Refused, "-v needs a value"):
            wrapper.split(["-v"])


class Limits(unittest.TestCase):
    def test_what_wasmtime_is_told(self):
        for args, want in [
            ([], []),
            (["--timeout", "60"], ["-W", "timeout=60000ms"]),
            (["--timeout=0.5"], ["-W", "timeout=500ms"]),
            (["--memory", "512"], ["-W", "max-memory-size=536870912"]),
        ]:
            options, rest = wrapper.split([*args, "info"])
            self.assertEqual((wrapper.limits(options), rest), (want, ["info"]))

    def test_what_is_no_limit(self):
        for args in ["0", "0.0001", "-1", "1m", "x", ""], ["0", "63", "1.5", "512M", "x", ""]:
            name = "--timeout" if "1m" in args else "--memory"
            for value in args:
                options, _ = wrapper.split([name, value])
                with self.assertRaisesRegex(wrapper.Refused, f"{name} {value}: give"):
                    wrapper.limits(options)


class Folders(unittest.TestCase):
    def test_a_folder_and_its_name(self):
        for spec, windows, want in [
            ("/srv/in:/docs", False, ("/srv/in", "/docs")),
            ("/srv/in:/docs/", False, ("/srv/in", "/docs")),
            ("/srv/in", False, ("/srv/in", "/in")),
            ("/srv/in/", False, ("/srv/in/", "/in")),
            ("a:b:/docs", False, ("a:b", "/docs")),
            (r"C:\Docs", True, (r"C:\Docs", "/Docs")),
            (r"C:\Docs:/in", True, (r"C:\Docs", "/in")),
            ("C:/Docs", True, ("C:/Docs", "/Docs")),
            ("C:/Docs:/in", True, ("C:/Docs", "/in")),
            (r"..\Docs:/in", True, (r"..\Docs", "/in")),
        ]:
            self.assertEqual(wrapper.volume(spec, windows), want, spec)

    def test_a_folder_named_by_where_it_is(self):
        here = pathlib.Path.cwd()
        self.assertEqual(wrapper.volume(".", False), (".", f"/{here.name}"))
        self.assertEqual(wrapper.volume("..", False), ("..", f"/{here.parent.name}"))

    def test_a_name_that_is_not_one_level_deep(self):
        for spec in ["/a:/b/c", "/a:b", "/a:", "/a:/", "/a:/..", "/a:/."]:
            with self.assertRaisesRegex(wrapper.Refused, "one level deep", msg=spec):
                wrapper.volume(spec, False)
        with self.assertRaisesRegex(wrapper.Refused, "say what to call it"):
            wrapper.volume("/", False)

    def test_what_is_granted(self):
        options, _ = wrapper.split(["-v", "/a:/in", "--home", "/h", "-e", "LANG", "-e", "A=b=c"])
        self.assertEqual(
            wrapper.grants(options),
            ["--dir", ".", "--dir", "/a::/in", "--dir", "/h::/home"]
            + ["--env", "HOME=/home", "--env", "LANG", "--env", "A=b=c"],
        )
        self.assertEqual(wrapper.grants(wrapper.split(["--no-cwd"])[0]), [])

    def test_two_folders_of_one_name(self):
        for args in [["-v", "/a:/in", "-v", "/b/in"], ["-v", "/a:/home", "--home", "/h"]]:
            with self.assertRaisesRegex(wrapper.Refused, "two folders"):
                wrapper.grants(wrapper.split(args)[0])


class Releases(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.cache = pathlib.Path(folder.name) / "grind-wasi"
        self.asked = []
        self.latest = "v0.10.0"
        self.checksum = hashlib.sha256(b"wasm").hexdigest()
        self.offline = False
        patch = mock.patch.object(wrapper, "fetch", self.fetch)
        patch.start()
        self.addCleanup(patch.stop)

    def fetch(self, url):
        self.asked.append(url.removeprefix(wrapper.RELEASES))
        if self.offline:
            raise urllib.error.URLError("no network")
        if url.endswith("/latest"):
            return f"{wrapper.RELEASES}/tag/{self.latest}", b""
        if "v0.1.0" in url:
            raise urllib.error.HTTPError(url, 404, "Not Found", None, io.BytesIO())
        return url, f"{self.checksum}  name\n".encode() if url.endswith(".sha256") else b"wasm"

    def release(self, version):
        self.said = io.StringIO()
        with contextlib.redirect_stderr(self.said):
            return wrapper.release(self.cache, version)

    def test_a_release_is_downloaded_once(self):
        path = self.release("0.9.0")
        self.assertEqual(path, self.cache / "grind-0.9.0-wasi.wasm")
        self.assertEqual(path.read_bytes(), b"wasm")
        name = "/download/v0.9.0/grind-0.9.0-wasi.wasm"
        self.assertEqual(self.asked, [name, f"{name}.sha256"])
        self.assertEqual(self.release("v0.9.0"), path)
        self.assertEqual(len(self.asked), 2)

    def test_one_that_is_not_what_was_released_is_not_kept(self):
        for self.checksum in ["0" * 64, ""]:
            with self.assertRaisesRegex(wrapper.Refused, "does not match its checksum"):
                self.release("latest")
            self.assertEqual([p.name for p in self.cache.iterdir()], ["latest"])

    def test_the_latest_is_looked_up_once_a_day(self):
        self.release("latest")
        self.latest = "v0.11.0"
        self.assertEqual(self.release("latest").name, "grind-0.10.0-wasi.wasm")
        self.assertEqual(self.asked.count("/latest"), 1)
        yesterday = time.time() - wrapper.A_DAY - 1
        os.utime(self.cache / "latest", (yesterday, yesterday))
        self.assertEqual(self.release("latest").name, "grind-0.11.0-wasi.wasm")

    def test_without_a_network_the_newest_kept_is_used(self):
        self.release("0.9.0")
        self.release("0.10.0")
        self.offline = True
        self.assertEqual(self.release("latest").name, "grind-0.10.0-wasi.wasm")
        self.assertIn("using grind v0.10.0", self.said.getvalue())
        with self.assertRaisesRegex(wrapper.Refused, "cannot download grind"):
            self.release("0.8.0")

    def test_without_a_network_and_nothing_kept(self):
        self.offline = True
        with self.assertRaisesRegex(wrapper.Refused, "cannot download grind"):
            self.release("latest")

    def test_a_version_that_is_none_or_has_no_component(self):
        with self.assertRaisesRegex(wrapper.Refused, "not a grind release"):
            self.release("../../etc")
        with self.assertRaisesRegex(wrapper.Refused, "no WASI component of grind v0.1.0"):
            self.release("0.1.0")


class Wasmtime(unittest.TestCase):
    def ask(self, says):
        done = mock.Mock(stdout=says)
        with (
            mock.patch.object(wrapper.shutil, "which", return_value="/bin/wasmtime"),
            mock.patch.object(wrapper.subprocess, "run", return_value=done),
        ):
            return wrapper.wasmtime()

    def test_one_new_enough(self):
        for says in ["wasmtime 48.0.0 (abc 2026-01-01)", "wasmtime-cli 51.0.1"]:
            self.assertEqual(self.ask(says), "/bin/wasmtime")

    def test_one_that_is_not(self):
        with self.assertRaisesRegex(wrapper.Refused, "is version 47, in which grind crashes"):
            self.ask("wasmtime 47.0.2")
        with self.assertRaisesRegex(wrapper.Refused, "does not say"):
            self.ask("")
        with mock.patch.object(wrapper.shutil, "which", return_value=None):
            with self.assertRaisesRegex(wrapper.Refused, "not on PATH"):
                wrapper.wasmtime()

    def test_a_compiled_component_is_said_to_be_one(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(wrapper, "wasmtime", return_value="w"):
            for name, said in [("grind.wasm", []), ("grind.cwasm", ["--allow-precompiled", "-C", "cache=n"])]:
                path = pathlib.Path(folder, name)
                path.touch()
                run = wrapper.command(["--wasm", str(path), "--no-cwd", "info"])
                self.assertEqual(run, ["w", "run", *said, str(path), "info"])


if __name__ == "__main__":
    unittest.main()
