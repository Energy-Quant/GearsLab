#!/usr/bin/env python3
"""Check launcher seat preselection in an isolated SolidCraft desktop session."""

import argparse
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import tempfile

from check_motion_companion import manual_click, until
from check_shaft_fit import (
    SHAFTS, cli, close, cylinder_params, environment, fixture_geometry, package_info,
    report, unchanged_state, verify_fit, verify_mounts,
)
from check_shaft_fit_gui import MEASURED, ocr, screenshot, scroll_form, set_ratio, stable_handle
from gearlab_motion import Refused, connect


def exercise(api, env, root, evidence, plugin, design):
    def cmd(command, **params):
        return api.engine(command, params)

    def handles(prefix):
        return api.call("ui.handles", {"prefix": prefix})

    def click_handle(name):
        def position():
            return next(((h["x"], h["y"]) for h in handles(name) if h["name"] == name), None)
        manual_click(env, root, *until(position))

    def click_field(key):
        manual_click(env, root, *stable_handle(api, key))

    def seat_row():
        rows = api.call("ui.selection")["dialog"] or []
        return next((row for row in rows if "Axial seats" in row["label"]), None)

    def show_seat():
        _, footer = stable_handle(api, "run")
        for _ in range(10):
            _, y = stable_handle(api, "field:seat_picks")
            if footer - 300 <= y <= footer - 65:
                return
            scroll_form(api, footer - 150 - y)
        raise AssertionError("The seat picker did not scroll into view")

    def verify_axis_summary(filename):
        screen = screenshot(api, evidence, filename)
        text = " ".join(ocr(screen, env).split())
        assert "Preselection" in text and "2/2" in text and MEASURED.search(text), text

    until(lambda: cmd("document.list")["documents"],
          lambda docs: any(d["active"] and d["path"] == str(design) for d in docs))
    until(lambda: api.call("ui.inspect")["viewport"])
    api.call("ui.prefs", {"language": "en"})
    fixture = fixture_geometry(cmd)
    before = unchanged_state(cmd, plugin)
    axes = [
        {"type": "face", "body": body, "index": face["index"], "point": list(hit)}
        for body, _, _, _, hit in SHAFTS
        for face in fixture[body][0] if face["surface_type"] == "cylinder"
    ]
    assert len(axes) == 2, axes
    wheel, base, _, height, _ = SHAFTS[1]
    seat_face, = [f for f in fixture[wheel][0] if f["name"].endswith(":top")]
    seat = {"type": "face", "body": wheel, "index": seat_face["index"], "point": seat_face["point"]}

    def open_form():
        cmd("select.set", items=[*axes, seat])
        assert api.call("ui.selection")["selection"] == [*axes, seat]
        click_handle(f"toolbar:plugin_group:{plugin}:0")
        # Cylindrical is the first row in GearLab's declared ribbon group.
        first = min(until(lambda: handles("menu:entry:")), key=lambda h: h["y"])
        manual_click(env, root, first["x"], first["y"])
        click_field("field:build_mode")
        # The native choice popup exposes titles in its option handles.
        option = until(lambda: next((h for h in handles("")
                                     if "Attach to model" in h["name"]), None))
        manual_click(env, root, option["x"], option["y"])
        click_field("run")
        stable_handle(api, "field:seat_picks")
        row = until(seat_row, lambda row: row is not None and row["items"] == [seat])
        axis_row, = [r for r in api.call("ui.selection")["dialog"] if "Attachment references" in r["label"]]
        assert axis_row["items"] == [], axis_row
        assert not handles("plugin_dialog:field:join_target")
        return row

    row = open_form()
    verify_axis_summary("axis-snapshot-before-clear.png")
    show_seat()
    screenshot(api, evidence, "preselected-seat.png")
    click_handle(f'dialog:clear:{row["label"]}')
    until(seat_row, lambda row: row is not None and row["items"] == [])
    assert not handles("plugin_dialog:field:join_target")
    screenshot(api, evidence, "seat-cleared.png")
    scroll_form(api, 2000)
    until(lambda: stable_handle(api, "field:attachment_picks")[1],
          lambda y: y < stable_handle(api, "run")[1] - 100)
    verify_axis_summary("axis-snapshot-after-clear.png")
    click_field("cancel")
    until(lambda: not handles("plugin_dialog:cancel"))
    assert unchanged_state(cmd, plugin) == before

    open_form()
    set_ratio(api, env, root)
    click_field("run")
    result = until(lambda: cmd("storage.get", plugin=plugin)["document"],
                   lambda data: isinstance(data, dict) and data.get("build_mode") == "attached",
                   seconds=90)
    verify_fit(result)
    verify_mounts(cmd, fixture)
    measured = {body["name"]: body for body in cmd("inspect.measure")["bodies"]}
    station = base[2] + height
    for name in ("Pinion", "Wheel"):
        close(measured[name]["bbox"]["min"][2], station)
    joints = {joint["name"]: joint for joint in cmd("joint.inspect")["joints"]}
    snap = joints["GearLab mount 2"]["a"]
    assert snap["resolves"] and snap["snap"]["end"] == seat_face["name"], snap
    close(snap["frame"]["origin"][2], station)
    screenshot(api, evidence, "seat-applied.png")
    report("launcher_seat_applied", shaft_picks=axes, seat=seat, station_mm=station,
           circle=snap["snap"]["face"], end=snap["snap"]["end"])


def run(archive, root, evidence):
    env = environment(root)
    env.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_HEADLESS_OUTPUTS="1",
               SOLIDCRAFT_WINDOW_RUNNER="eframe", WLR_RENDERER="gles2",
               SOLIDCRAFT_PLUGINS_DIR=str(root / "plugins"))
    package, sha = package_info(archive, env)
    cli(env, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": package["approval"], "archive": sha}))
    design = root / "seat.sc"
    script = root / "fixture.json"
    script.write_text(json.dumps([{"command": "solid.cylinder", "params": params}
                                  for params in cylinder_params()]), encoding="utf-8")
    cli(env, "run", script, "--save", design)
    control = Path(env["SOLIDCRAFT_CONTROL_DIR"])
    control.mkdir(mode=0o700)
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    with (evidence / "host.log").open("w") as log:
        process = subprocess.Popen(
            ["cage", "--", "solidcraft", "--new-instance", "--control", str(port), str(design)],
            env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True,
        )
        api = None
        try:
            api = connect(port, control, process)
            exercise(api, env, root, evidence, package["id"], design)
        except Exception:
            if api:
                screenshot(api, evidence, "failure.png")
                (evidence / "failure-handles.json").write_text(json.dumps(
                    api.call("ui.handles", {}), indent=2), encoding="utf-8")
            raise
        finally:
            if api:
                try:
                    api.call("app.quit", {"force": True, "ask": False})
                except (Refused, EOFError, OSError):
                    pass
                api.lines.close()
                api.sock.close()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGTERM)
                process.wait(timeout=10)
    report("gui_pass", zip_sha256=sha, evidence=str(evidence))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    evidence = args.evidence.resolve()
    evidence.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="seat-menu-", dir="/tmp") as tmp:
        run(args.archive.resolve(strict=True), Path(tmp), evidence)
