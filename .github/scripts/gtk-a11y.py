#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
"""The GNOME spreadsheet as a screen reader finds it, over AT-SPI (doc/sheet-shell.md).

  dbus-run-session xvfb-run -a python3 .github/scripts/gtk-a11y.py EXE

The bus, which has to be its own, is the
accessibility bus too, so nothing of the desktop's is asked or started.
"""

import ctypes
import os
import subprocess
import sys
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

PATIENCE = 30
DOWN, RETURN, PAGE_DOWN = 0xFF54, 0xFF0D, 0xFF56
REGISTRY = "/usr/libexec/at-spi2-registryd"

BOOK = """<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
    xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
    xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
    xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2"
    office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
<office:body><office:spreadsheet><table:table table:name="Costs">
<table:table-row>
<table:table-cell office:value-type="string"><text:p>Item</text:p></table:table-cell>
<table:table-cell office:value-type="string"><text:p>Amount</text:p></table:table-cell>
</table:table-row>
<table:table-row>
<table:table-cell office:value-type="string"><text:p>Rent</text:p></table:table-cell>
<table:table-cell office:value-type="float" office:value="42"><text:p>42</text:p></table:table-cell>
</table:table-row>
<table:table-row>
<table:table-cell/>
<table:table-cell table:formula="of:=[.B2]*2" office:value-type="float" office:value="84">
<text:p>84</text:p></table:table-cell>
</table:table-row>
</table:table></office:spreadsheet></office:body></office:document>
"""


def children(node):
    return [node.get_child_at_index(at) for at in range(node.get_child_count())]


def find(node, role):
    if node is None:
        return None
    if node.get_role() == role:
        return node
    return next((found for child in children(node) if (found := find(child, role))), None)


def grid_of(pid):
    """The grid of the program `pid`, once it is there."""
    for app in children(Atspi.get_desktop(0)):
        if app is not None and app.get_process_id() == pid:
            return find(app, Atspi.Role.TABLE)
    return None


def named(grid):
    grid.clear_cache()
    return {part.get_name(): part for part in children(grid)}


def focused(parts):
    here = Atspi.StateType.FOCUSED
    return [name for name, part in parts.items() if part.get_state_set().contains(here)]


class Keyboard:
    """Keys pressed on the X server, in the one window, which no window manager gives the keyboard."""

    def __init__(self):
        x11, test = ctypes.CDLL("libX11.so.6"), ctypes.CDLL("libXtst.so.6")
        x11.XOpenDisplay.restype = ctypes.c_void_p
        x11.XDefaultRootWindow.restype = ctypes.c_ulong
        self.x11, self.test, self.display = x11, test, ctypes.c_void_p(x11.XOpenDisplay(None))

    def focus(self):
        """Taken away first: a window that was not ready the last time hears of it only as news."""
        x11 = self.x11
        x11.XSetInputFocus(self.display, ctypes.c_ulong(0), 1, ctypes.c_ulong(0))
        root, parent = ctypes.c_ulong(), ctypes.c_ulong()
        found, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
        top = ctypes.c_ulong(x11.XDefaultRootWindow(self.display))
        out = [ctypes.byref(answer) for answer in (root, parent, found, count)]
        x11.XQueryTree(self.display, top, *out)
        attributes = (ctypes.c_int * 64)()
        for window in found[: count.value]:
            x11.XGetWindowAttributes(self.display, ctypes.c_ulong(window), attributes)
            if attributes[2] > 200 and attributes[3] > 200:
                x11.XSetInputFocus(self.display, ctypes.c_ulong(window), 1, ctypes.c_ulong(0))
        x11.XSync(self.display, 0)
        time.sleep(0.5)

    def press(self, *keys):
        for key in keys:
            code = self.x11.XKeysymToKeycode(self.display, ctypes.c_ulong(key))
            for down in (1, 0):
                self.test.XTestFakeKeyEvent(self.display, code, down, ctypes.c_ulong(0))
            self.x11.XSync(self.display, 0)
            time.sleep(0.3)


def named(grid):
    grid.clear_cache()
    return {part.get_name(): part for part in children(grid)}


def focused(parts):
    here = Atspi.StateType.FOCUSED
    return [name for name, part in parts.items() if part.get_state_set().contains(here)]


def focus_window():
    """Give the one window the keyboard, which a window manager would."""
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    root, parent, found, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    top = ctypes.c_ulong(x11.XDefaultRootWindow(display))
    x11.XQueryTree(
        display, top, ctypes.byref(root), ctypes.byref(parent), ctypes.byref(found), ctypes.byref(count)
    )
    seen = ctypes.create_string_buffer(256)
    for window in found[: count.value]:
        x11.XGetWindowAttributes(display, ctypes.c_ulong(window), seen)
        width, height = (int.from_bytes(seen[at : at + 4], sys.byteorder) for at in (8, 12))
        if width > 200 and height > 200:
            x11.XSetInputFocus(display, ctypes.c_ulong(window), 2, ctypes.c_ulong(0))
    x11.XSync(display, 0)
    time.sleep(0.5)


def main(exe):
    os.environ["AT_SPI_BUS_ADDRESS"] = os.environ["DBUS_SESSION_BUS_ADDRESS"]
    registry = subprocess.Popen([REGISTRY])
    time.sleep(1)
    failed = []

    def check(what, true):
        """`true` is an answer, or asked of the parts until it is yes: a window takes its time."""
        until, parts = time.monotonic() + PATIENCE / 3, None
        while callable(true):
            parts = named(grid)
            if true(parts):
                true = True
            elif time.monotonic() > until:
                true = False
            else:
                time.sleep(0.2)
        print("ok  " if true else "FAIL", what, "" if true or not parts else (focused(parts), list(parts)))
        if not true:
            failed.append(what)

    with tempfile.TemporaryDirectory() as folder:
        book = os.path.join(folder, "book.fods")
        with open(book, "w", encoding="utf-8") as file:
            file.write(BOOK)
        env = dict(os.environ, GDK_BACKEND="x11", GTK_A11Y="atspi", XDG_CONFIG_HOME=folder, XDG_STATE_HOME=folder)
        env.pop("WAYLAND_DISPLAY", None)
        window = subprocess.Popen([exe, book], env=env)
        try:
            Atspi.init()
            grid, until = None, time.monotonic() + PATIENCE
            while grid is None and time.monotonic() < until and window.poll() is None:
                time.sleep(0.5)
                grid = grid_of(window.pid)
            if grid is None:
                sys.exit("no grid was found")
            since = time.monotonic()
            parts = named(grid)
            print(f"{len(parts)} parts in {time.monotonic() - since:.1f} s")
            check("the column's heading", "B, Amount" in parts)
            check("a cell, its column's heading and its value", "B2, Amount, 42" in parts)
            check("a formula", "B3, Amount, 84. formula" in parts)
            check("an empty cell", "C5, empty" in parts)
            if "B2, Amount, 42" in parts and "B3, Amount, 84. formula" in parts:
                cell, below = parts["B2, Amount, 42"], parts["B3, Amount, 84. formula"]
                check("a cell is a cell", cell.get_role() == Atspi.Role.TABLE_CELL)
                here, there = (part.get_extents(Atspi.CoordType.WINDOW) for part in (cell, below))
                check("each is where it is drawn", here.width > 20 and there.y >= here.y + here.height - 1 > here.y)
            keyboard = Keyboard()

            def first(parts):
                here = focused(parts) == ["A1, Item"]
                if not here:
                    keyboard.focus()
                return here

            check("the first cell has the keyboard", first)
            keyboard.press(DOWN, ord("7"), RETURN)
            check("what is typed is there", lambda parts: "A2, Item, 7" in parts and "A2, Item, Rent" not in parts)
            check("the keyboard's cell follows", lambda parts: focused(parts) == ["A3, Item, empty"])
            keyboard.press(PAGE_DOWN, PAGE_DOWN)
            row = lambda name: int(name.split(",")[0][1:])
            check("the cell scrolled to is there", lambda parts: [r for r in map(row, focused(parts)) if r > 12])
            check("and those out of view are not", lambda parts: not any(name.startswith("A2,") for name in parts))
        finally:
            window.terminate()
            window.wait(10)
            registry.terminate()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
