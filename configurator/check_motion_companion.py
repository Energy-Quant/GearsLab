#!/usr/bin/env python3
"""Linux GUI regression: python check_motion_companion.py /path/to/gearlab-configurator.zip.

Starts a headless Cage compositor, scratch profile and the actual companion. Never
connects to a pre-existing port. Keeps screenshots, the applied design and logs in target/.
"""
import hashlib
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile
import time

import gearlab_motion as gm


HERE = Path(__file__).resolve().parent


def until(read, predicate=bool, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = read()
        if predicate(value):
            return value
        time.sleep(0.15)
    raise AssertionError("Timed out: " + repr(value)[:500])


def manual_click(env, root, x, y):
    # Real pointer events, only inside this test's private compositor and Unix socket.
    runtime = Path(env["XDG_RUNTIME_DIR"])
    index = len(list(runtime.glob("*.rfb")))
    endpoint = runtime / f"{index}.rfb"
    display = next(p.name for p in runtime.glob("wayland-*") if p.is_socket())
    with (root / "pointer.log").open("w") as output:
        server = subprocess.Popen(["wayvnc", "--unix-socket", "--socket", str(runtime / f"ctl{index}"),
                                   str(endpoint)], env={**env, "WAYLAND_DISPLAY": display},
                                  stdout=output, stderr=output)
        try:
            until(endpoint.is_socket)
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(5)
                sock.connect(str(endpoint))
                with sock.makefile("rb") as reply:
                    assert reply.read(12).startswith(b"RFB 003.")
                    sock.sendall(b"RFB 003.008\n")
                    assert 1 in reply.read(reply.read(1)[0])
                    sock.sendall(b"\x01")
                    assert reply.read(4) == bytes(4)
                    sock.sendall(b"\x01")
                    info = reply.read(24)
                    assert struct.unpack(">HH", info[:4]) == (1280, 720)
                    reply.read(struct.unpack(">I", info[20:])[0])
                    for mask in (0, 1, 0):
                        sock.sendall(struct.pack(">BBHH", 5, mask, round(x), round(y)))
                        time.sleep(0.15)
        finally:
            server.terminate()
            server.wait(timeout=5)


def check(archive):
    target = HERE / "target"
    target.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="motion-", dir=target))
    print("Isolated fixture:", root, flush=True)
    env = os.environ.copy()
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "SOLIDCRAFT_CONTROL_DIR", "SOLIDCRAFT_CONTROL_TOKEN"):
        env.pop(key, None)
    for key in ("HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME",
                "SOLIDCRAFT_SETTINGS_DIR", "XDG_RUNTIME_DIR", "TMPDIR"):
        folder = root / ("rt" if key == "XDG_RUNTIME_DIR" else key.lower())
        folder.mkdir(mode=0o700)
        env[key] = str(folder)
    env.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_HEADLESS_OUTPUTS="1",
               PYTHONDONTWRITEBYTECODE="1")

    def cli(*args, stdin=None):
        return json.loads(subprocess.check_output(["solidcraft-cli", *args], input=stdin,
                                                  env=env, cwd=root, text=True))

    approval = cli("plugin", "check", str(archive), "--json")["approval"]
    cli("--keep-plugin-approvals", "exec", "plugin.install", json.dumps({
        "path": str(archive), "approval": approval, "archive": hashlib.sha256(archive.read_bytes()).hexdigest()}))
    fixture = root / "bearings.sc"
    dims = [{"base": [x, 3, 5], "radius": 2, "height": 6, "body_name": name, "operation": "new"}
            for x, name in [(12, "Support A"), (84, "Support B")]]
    cli("run", "-", "--results", stdin=json.dumps(
        [{"command": "solid.cylinder", "params": d} for d in dims] +
        [{"command": "file.save", "params": {"path": str(fixture)}}]))
    with (root / "cage.log").open("w") as log:
        process = subprocess.Popen(["cage", "--", sys.executable, str(HERE / "gearlab_motion.py"),
                                    str(fixture)], env=env, cwd=root, stdout=log, stderr=log)
        try:
            location = until(lambda: next(Path(env["TMPDIR"]).glob("gearlab-control-*/current.port"), None))
            port = int(location.read_text())
            api = gm.connect(port, location.parent, None)
            until(lambda: api.engine("document.list")["documents"],
                  lambda docs: len(docs) == 1 and docs[0]["path"] == str(fixture))
            time.sleep(1.2)  # Establish a baseline before the edit.
            dialog = lambda: api.call("ui.inspect")["dialog"]
            plugin_dir = Path(env["XDG_DATA_HOME"]) / "solidcraft" / "plugins" / gm.PLUGIN

            def run(entry, values):
                return api.engine("plugin.run", {"path": str(plugin_dir), "approval": approval,
                                  "entry": entry, "params": values})["result"]

            def handle_click(name):
                handle = until(lambda: next((h for h in api.call("ui.handles", {"prefix": name})
                                             if h["name"] == name), None))
                manual_click(env, root, handle["x"], handle["y"])

            def apply(form=False):
                api.engine("select.set", {"items": [{"type": "face", "body": d["body_name"], "index": 0}
                                                   for d in dims]})
                values = run("capture-datums", {})
                if not form:
                    return run("spur", values)["motion_study"]["study"]
                api.call("ui.start", {"command": "plugin.edit", "params": {
                    "plugin": gm.PLUGIN, "entry": "spur", "params": values}})
                handle_click("plugin_dialog:run")
                return until(lambda: gm.attached(api), seconds=60)[0]

            def explicit(study):
                return subprocess.run([sys.executable, str(HERE / "gearlab_motion.py"), "--connect", str(port),
                                       "--control-dir", str(location.parent), "--open-study", str(study)],
                                      env=env, capture_output=True, text=True).returncode

            def dismiss():
                handle_click("dialog:cancel")
                until(dialog, lambda d: d is None)

            def untouched():
                for _ in range(8):
                    time.sleep(0.2)
                    assert dialog() is None

            study = apply(form=True)
            opened = until(dialog)
            assert opened["commands"][0]["params"]["study"] == study
            assert api.engine("component.list")["pending_moves"] == []
            api.call("ui.screenshot", {"path": str(root / "after-apply.png")})
            # Only the test stands in for a user pressing Play on the 1280x720 test display.
            # Nothing in the shipped companion sends input events or drives a joint.
            manual_click(env, root, 568, 582)
            until(lambda: api.engine("component.list")["pending_moves"])
            for i in range(2):
                time.sleep(0.65)
                api.call("ui.screenshot", {"path": str(root / f"native-play-{i}.png")})
            dismiss()
            saved = root / "applied.sc"
            api.engine("file.save", {"path": str(saved)})
            untouched()
            # Parts mode in a new document is not an attached build. Reopening a saved
            # mechanism is not a fresh transition, either.
            api.engine("file.new", {"name": "Parts"})
            time.sleep(1)
            assert run("spur", {"build_mode": "parts"})["build_mode"] == "parts"
            untouched()
            api.engine("file.save", {"path": str(root / "parts.sc")})
            api.engine("doc.open", {"path": str(saved)})
            # document.close guards the active tab. Only the driver changes tabs, never the companion.
            for doc in api.engine("document.list")["documents"]:
                if not doc["active"]:
                    api.engine("document.activate", {"document_id": doc["document_id"]})
                    api.call("document.close", {"document_id": doc["document_id"]})
            untouched()
            assert explicit(study + 12345) != 0 and dialog() is None
            assert explicit(study) == 0 and dialog()["commands"][0]["params"]["study"] == study
            dismiss()
            api.call("ui.start", {"command": "solid.box"})
            before = dialog()
            assert explicit(study) != 0 and dialog()["command"] == before["command"]
            dismiss()
            # No delayed automatic open when a build happens in the second tab. Switch
            # between both tabs and then return to just one.
            first = gm.identity(api)[0]
            api.engine("doc.open", {"path": str(fixture), "new_tab": True})
            second = gm.identity(api)[0]
            assert len(api.engine("document.list")["documents"]) == 2
            time.sleep(1)
            apply()
            untouched()
            for doc in [first, second, first, second, first]:
                api.engine("document.activate", {"document_id": doc})
            if next(d for d in api.engine("document.list")["documents"] if d["active"])["dirty"]:
                api.engine("file.save", {"path": str(root / "first-end.sc")})
            api.call("document.close", {"document_id": first})
            untouched()
            api.engine("file.save", {"path": str(root / "second.sc")})
            assert (root / "cage.log").read_text().count("Press Play in SolidCraft.") == 1
            assert api.call("app.quit", {"ask": False})["quitting"]
            process.wait(timeout=10)
            print("PASS: native Apply/Play, parts, reopen, explicit id, busy dialog, two tabs, one automatic open")
        finally:
            if process.poll() is None:
                process.terminate()  # Only this test's disposable compositor.
                process.wait(timeout=10)


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(strict=True))
