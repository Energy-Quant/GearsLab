#!/usr/bin/env python3
"""Open the native Motion Study after a new GearLab attached build. Never press Play."""

import argparse
import json
import os
from pathlib import Path
import re
import socket
import stat
import subprocess
import sys
import tempfile
import time


PLUGIN = "gearlab-configurator"
POLL = 0.45


class Refused(Exception):
    """The host did not accept the request."""


class Control:
    def __init__(self, sock, token):
        self.sock = sock
        self.lines = sock.makefile("rb")
        self.token = token
        self.serial = 0

    def call(self, method, params=None):
        self.serial += 1
        request = {"id": self.serial, "method": method, "params": params or {}}
        if self.token:
            request["token"], self.token = self.token, None
        self.sock.sendall(json.dumps(request).encode() + b"\n")
        line = self.lines.readline(16 * 1024 * 1024 + 1)
        if not line:
            raise EOFError
        if not line.endswith(b"\n"):
            raise ValueError("Invalid control reply")
        result = json.loads(line)
        if result.get("id") != self.serial or result.get("running"):
            raise ValueError("Uncertain control reply; no retry")
        if result.get("ok") is not True:
            raise Refused(result.get("error", method))
        return result["result"]

    def engine(self, cmd, params=None):
        return self.call("engine.execute", {"command": cmd, "params": params or {}})


def identity(api):
    state = api.call("document.revision")
    doc, revision = state.get("document_id"), state.get("revision")
    if not isinstance(doc, str) or type(revision) is not int:
        raise ValueError("No document revision")
    return doc, revision


def sole_tab(api, doc):
    result = api.engine("document.list")
    docs = result.get("documents")
    return (result.get("start_page") is False and result.get("active_document_id") == doc
            and isinstance(docs, list) and len(docs) == 1 and docs[0].get("document_id") == doc)


def attached(api):
    slot = api.engine("storage.get", {"plugin": PLUGIN})
    if slot.get("plugin") != PLUGIN or "document" not in slot:
        raise ValueError("Unrecognized plugin storage response")
    record = slot["document"]
    if not isinstance(record, dict) or record.get("build_mode") != "attached":
        return None
    item = record.get("motion_study")
    if (not isinstance(item, dict) or type(item.get("study")) is not int or item["study"] < 0
            or not isinstance(item.get("name"), str) or not item["name"]):
        return False  # Already attached but not a usable GearLab study; never arm from here.
    return (item["study"], item["name"])


def idle(api):
    jobs = api.call("control.running")
    if jobs.get("running") != [] or jobs.get("background"):
        return False
    state = api.call("ui.inspect")
    if (state.get("documents") != 1 or state.get("windows") != []
            or state.get("tool", True) is not None or state.get("dialog", True) is not None
            or any(state.get(k) is not False for k in
                   ("home", "quitting", "quit_requested", "file_busy", "file_picker_busy"))
            or state.get("ui", {}).get("paletteOpen") is not False
            or state.get("preview", {}).get("busy") is not False
            or state.get("preview", {}).get("active") is not False):
        return False
    windows = api.engine("tab.window.list").get("windows")
    views = api.engine("tab.view.list").get("views")
    if (not isinstance(windows, list) or len(windows) != 1 or windows[0].get("id") != 0
            or not isinstance(views, list) or len(views) != 1 or views[0].get("kind") != "model"
            or api.call("ui.menu").get("open") is not False):
        return False
    # Plugin forms are separate from ui.inspect.dialog in 0.53.
    handles = api.call("ui.handles")
    blocked = ("plugin_dialog:", "sketch_palette:", "prefs:", "operation:stop")
    return isinstance(handles, list) and not any(h["name"].startswith(blocked) for h in handles)


def open_study(api, stamp, item):
    if not item or not sole_tab(api, stamp[0]) or not idle(api):
        return False
    studies = api.engine("motion.list")["studies"]
    if sum((s["id"], s["name"]) == item for s in studies) != 1:
        return False
    # The stock GUI offers no atomic "start if document/revision/idle still matches".
    # Never activate a tab or dismiss a tool. Drop ambiguous transitions, don't queue them.
    if not sole_tab(api, stamp[0]) or not idle(api) or identity(api) != stamp:
        return False
    result = api.call("ui.start", {"command": "motion.study", "params": {"study": item[0]}})
    dialog = result.get("dialog") or {}
    if dialog.get("command") != "motion.study" or not any(
        cmd.get("params", {}).get("study") == item[0] for cmd in dialog.get("commands", []) or []
    ):
        raise Refused("The host did not confirm opening the requested study; no retry")
    print(f"GearLab: Motion Study #{item[0]} open. Press Play in SolidCraft.", flush=True)
    return True


def watch(api, explicit=None):
    # Polling the cheap document pair avoids consuming design.changed during a long Apply.
    # Every new active document (including one just reopened) starts at its CURRENT baseline.
    previous = stamp = None
    was_attached = False
    seen = set()
    while True:
        try:
            now = identity(api)
            if stamp != now or explicit is not None:
                doc = now[0]
                if not sole_tab(api, doc):
                    previous, stamp = None, None
                    if explicit is not None:
                        raise Refused("Open one design and close other tabs or the Start page")
                else:
                    item = attached(api)
                    if identity(api) != now:
                        if explicit is not None:
                            raise Refused("The active design changed")
                        time.sleep(POLL)
                        continue
                    candidate = (doc == previous and not was_attached and item and (doc, item) not in seen)
                    previous, stamp, was_attached = doc, now, item is not None
                    if explicit is not None:
                        if not item or item[0] != explicit or not open_study(api, now, item):
                            raise Refused("Not the recorded study, or the GUI is busy")
                        return
                    if item:
                        seen.add((doc, item))  # Consume even when user is busy, or on undo/redo.
                    if candidate:
                        time.sleep(POLL)  # Let the plugin's progress/form close after commit.
                        if identity(api) == now:
                            open_study(api, now, item)
        except Refused:
            if explicit is not None:
                raise
            previous, stamp = None, None  # Rebaseline, never retry the same UI start.
        time.sleep(POLL)


def connect(port, folder, process):
    path = folder / f"{port}.token"
    if os.name == "posix":
        mode = folder.lstat()
        if not stat.S_ISDIR(mode.st_mode) or mode.st_uid != os.getuid() or mode.st_mode & 0o077:
            raise ValueError("Control directory must be private and owned by you (0700)")
    deadline = time.monotonic() + (40 if process else 0)
    while not path.exists():
        if time.monotonic() >= deadline or (process and process.poll() is not None):
            raise ValueError("SolidCraft control token not available")
        time.sleep(0.1)
    mode = path.lstat()
    if not stat.S_ISREG(mode.st_mode) or (os.name == "posix"
            and (mode.st_uid != os.getuid() or mode.st_mode & 0o077)):
        raise ValueError("Not a private SolidCraft token file")
    token = path.read_text(encoding="ascii").strip()
    if not re.fullmatch(r"[0-9a-fA-F]{64}", token):
        raise ValueError("Invalid control token file")
    return Control(socket.create_connection(("127.0.0.1", port), timeout=70), token)


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=
        "Keep one design tab open. Already attached designs, separate parts and busy windows "
        "are left alone. No plugin installation, file save, UI clicks or motion commands.")
    parser.add_argument("document", nargs="?", type=Path, help="optional design to open in the new process")
    parser.add_argument("--connect", type=int, metavar="PORT", help="watch a dedicated existing loopback instance")
    parser.add_argument("--control-dir", type=Path, help="its explicitly chosen private control directory")
    parser.add_argument("--open-study", type=int, metavar="ID", help="open the recorded native study once, even on an existing design")
    args = parser.parse_args()
    if ((args.connect is None) != (args.control_dir is None) or
            (args.connect is not None and (not 1 <= args.connect <= 65535 or args.document))):
        parser.error("--connect PORT requires --control-dir DIR and cannot open a document")
    if args.open_study is not None and args.connect is None:
        parser.error("--open-study requires an existing, fully loaded --connect instance")
    if args.document and not args.document.is_file():
        parser.error("document does not exist")
    process = tmp = api = None
    try:
        port, folder = args.connect, args.control_dir
        if port is None:
            tmp = tempfile.TemporaryDirectory(prefix="gearlab-control-")
            folder = Path(tmp.name)
            with socket.socket() as reserve:
                reserve.bind(("127.0.0.1", 0))
                port = reserve.getsockname()[1]
            env = dict(os.environ, SOLIDCRAFT_CONTROL_DIR=str(folder))
            env.pop("SOLIDCRAFT_CONTROL_TOKEN", None)
            cmd = ["solidcraft", "--new-instance", "--control", str(port)]
            if args.document:
                cmd.append(str(args.document.resolve()))
            process = subprocess.Popen(cmd, env=env)
        api = connect(port, folder, process)
        watch(api, args.open_study)
    except (EOFError, ConnectionResetError, BrokenPipeError, KeyboardInterrupt):
        return 0
    except (Refused, OSError, ValueError, KeyError) as exc:
        print(f"GearLab: {exc}", file=sys.stderr)
        return 1
    finally:
        if api:
            api.lines.close()
            api.sock.close()
        if tmp:
            tmp.cleanup()
    return 0


if __name__ == "__main__":
    sys.exit(main())
