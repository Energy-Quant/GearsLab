#!/usr/bin/env python3
"""Exercise native axial seat and explicit shaft join picks on a private desktop."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import tempfile
import time

from check_motion_companion import manual_click, until
from check_shaft_fit import (
    SHAFTS, cli, close, cylinder_params, environment, fixture_geometry, package_info, report,
    unchanged_state, verify_bodies, verify_fit, verify_mounts,
)
from check_shaft_fit_gui import (
    enable_preview, pick_sidewalls, screenshot, scroll_form, set_ratio, stable_handle,
)
from gearlab_motion import Refused, connect


def handle(api, key):
    name = f"plugin_dialog:{key}"
    return [h for h in api.call("ui.handles", {"prefix": name}) if h["name"] == name]


def pick_face(api, env, root, point, body, index):
    spot, = api.call("ui.worldToScreen", {"points": [point]})
    assert spot is not None, point
    pixel = [round(coord) for coord in spot]
    hit, = api.call("ui.pick", {"frame": "window", "pixels": [pixel]})["hits"]
    assert hit and (hit["body"], hit["face"]) == (body, index), (pixel, hit, body, index)
    assert hit.get("edge") is None and hit.get("vertex") is None, hit
    manual_click(env, root, *pixel)


def exercise(api, env, root, evidence, plugin, design, off_design):
    def cmd(command, **params):
        return api.engine(command, params)

    def click(key):
        manual_click(env, root, *stable_handle(api, key))

    def picks():
        fields = api.call("ui.selection")["dialog"] or []
        return [[(item["body"], item["index"]) for item in row["items"]]
                for row in fields if row["items"]]

    def open_form(mode):
        api.call("ui.start", {"command": "plugin.edit", "params": {
            "plugin": plugin, "entry": "new-cylindrical", "params": {"build_mode": mode},
        }})
        click("run")

    def cancel():
        click("cancel")
        until(lambda: not handle(api, "cancel"))

    def wait_for_design(path):
        until(lambda: cmd("document.list")["documents"],
              lambda docs: any(d["active"] and d["path"] == str(path) for d in docs))

    def click_visible_field(key):
        # A registered handle can still lie under the scroll area's fade or footer.
        _, footer = stable_handle(api, "run")
        for _ in range(12):
            rows = handle(api, f"field:{key}")
            y = rows[0]["y"] if len(rows) == 1 else footer
            if footer - 295 <= y <= footer - 56:
                manual_click(env, root, *stable_handle(api, f"field:{key}"))
                return
            scroll_form(api, 70 if y < footer - 295 else -95)
            time.sleep(0.35)
        raise AssertionError(f"Could not bring {key} into the form's visible scroll area")

    wait_for_design(design)
    until(lambda: api.call("ui.inspect")["viewport"])
    api.call("ui.prefs", {"language": "en"})
    fixture = fixture_geometry(cmd)
    revision = unchanged_state(cmd, plugin)
    original_motion = cmd("motion.list")
    pinion, wheel = [record[0] for record in SHAFTS]
    name, base, _, height, _ = SHAFTS[0]
    assert name == pinion
    end, = [f for f in fixture[pinion][0] if f["name"].endswith(":top")]
    seat = (pinion, end["index"])
    end_point = [base[0], base[1], base[2] + height]

    open_form("parts")
    stable_handle(api, "field:transmission_type")
    controls = ("seat_picks", "join_selected", "join_target")
    until(lambda: not any(handle(api, f"field:{field}") for field in controls))
    cancel()
    assert unchanged_state(cmd, plugin) == revision

    for action in ("cancel", "join", "mount"):
        if action == "mount":
            # Use a pristine copy of the same original shafts after the successful join.
            cmd("doc.open", path=str(off_design))
            wait_for_design(off_design)
            assert fixture_geometry(cmd) == fixture
            revision = unchanged_state(cmd, plugin)
        open_form("attached")
        stable_handle(api, "field:attachment_picks")
        api.call("ui.view", {"view": "front"})
        api.call("ui.camera", {"target": [30, 0, 12], "distance": 108})
        axes = pick_sidewalls(api, env, root, fixture)
        expected_axes = [[(pick["body"], pick["index"]) for pick in axes]]
        target = expected_axes[0][0]
        set_ratio(api, env, root)
        click_visible_field("seat_picks")
        api.call("ui.view", {"view": "top"})
        api.call("ui.camera", {"target": [30, 0, 12], "distance": 108})
        pick_face(api, env, root, end_point, *seat)
        until(picks, lambda rows: rows == [*expected_axes, [seat]])

        assert not handle(api, "field:join_target")
        click_visible_field("join_selected")
        click_visible_field("join_target")
        api.call("ui.view", {"view": "front"})
        api.call("ui.camera", {"target": [30, 0, 12], "distance": 108})
        pick_face(api, env, root, axes[0]["world"], *target)
        until(picks, lambda rows: rows == [*expected_axes, [seat], [target]])
        screenshot(api, evidence, f"native-picks-{action}.png")
        report("gui_native_seat_and_join_picks", axes=expected_axes[0], seat=seat, target=target)

        if action == "cancel":
            enable_preview(api, env, root, evidence)
            state = until(lambda: api.call("ui.inspect")["preview"],
                          lambda p: p["active"] and not p["busy"], seconds=35)
            assert not state["error"] and not state["replaced"], state
            assert unchanged_state(cmd, plugin) == revision
            assert fixture_geometry(cmd) == fixture
            screenshot(api, evidence, "manufacturing-preview.png")
            cancel()
            until(lambda: not api.call("ui.inspect")["preview"]["active"])
            assert unchanged_state(cmd, plugin) == revision
            assert fixture_geometry(cmd) == fixture
            report("gui_cancel_preview_and_retry")
            continue

        if action == "mount":
            click_visible_field("join_selected")
            until(lambda: handle(api, "field:join_selected")
                  and not handle(api, "field:join_target"))
            screenshot(api, evidence, "join-switched-off.png")
            click("run")
            result = until(lambda: cmd("storage.get", plugin=plugin)["document"],
                           lambda data: isinstance(data, dict) and data.get("motion_study"),
                           seconds=90)
            verify_fit(result)
            assert not result.get("manufacturing"), result
            assert cmd("document.revision") != revision[0]
            verify_bodies(cmd, fixture)
            mounts = verify_mounts(cmd, fixture)
            study, = cmd("motion.list")["studies"]
            assert study["id"] == result["motion_study"]["study"], result
            measured = {body["name"]: body for body in cmd("inspect.measure")["bodies"]}
            for name in ("Pinion", "Wheel"):
                close(measured[name]["bbox"]["min"][2], end_point[2])
            screenshot(api, evidence, "join-off-mounted-assembly.png")
            report("gui_join_off_applied_mounted_assembly", center_mm=result["center_mm"],
                   ratio=result["ratio"], seat_z_mm=end_point[2], mounts=mounts,
                   bodies=sorted(measured), motion_study=study["id"])
            continue

        click("run")
        result = until(lambda: cmd("storage.get", plugin=plugin)["document"],
                       lambda data: isinstance(data, dict) and data.get("manufacturing") is True,
                       seconds=90)
        verify_fit(result)
        assert result["connected_solid"] is True and result["target_body"] == pinion, result
        assert result["role_body"] == "Pinion" and result["motion_study"] is None, result
        assert cmd("document.revision") != revision[0]
        joints = cmd("joint.list")
        for key in ("joints", "origins"):
            assert joints[key] == revision[2][key], joints
        assert cmd("motion.list") == original_motion
        measured = {body["name"]: body for body in cmd("inspect.measure")["bodies"]}
        assert set(measured) == {pinion, wheel, "Wheel"}, measured.keys()
        assert measured[wheel] == fixture[wheel][1], (measured[wheel], fixture[wheel][1])
        solid = measured[pinion]
        assert solid["closed"] is True and solid["kernel"]["shells"] == 1, solid
        assert solid["volume_mm3"] > fixture[pinion][1]["volume_mm3"], solid
        close(solid["bbox"]["min"][2], base[2])
        close(measured["Wheel"]["bbox"]["min"][2], end_point[2])
        assert solid["bbox"]["max"][2] > end_point[2], solid
        screenshot(api, evidence, "manufacturing-applied.png")
        report("gui_applied_manufacturing_solid", target=pinion, seat_z_mm=end_point[2],
               center_mm=result["center_mm"], ratio=result["ratio"], bodies=sorted(measured))


def run(archive, root, evidence):
    env = environment(root)
    env.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_HEADLESS_OUTPUTS="1")
    env.setdefault("SOLIDCRAFT_WINDOW_RUNNER", "eframe")
    env.setdefault("WLR_RENDERER", "gles2")
    package, sha = package_info(archive, env)
    cli(env, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": package["approval"], "archive": sha}))
    design = root / "seat.sc"
    script = root / "fixture.json"
    commands = [{"command": "solid.cylinder", "params": params} for params in cylinder_params()]
    script.write_text(json.dumps(commands), encoding="utf-8")
    cli(env, "run", script, "--save", design)
    off_design = root / "seat-join-off.sc"
    shutil.copyfile(design, off_design)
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
            exercise(api, env, root, evidence, package["id"], design, off_design)
        except Exception:
            if api:
                try:
                    screenshot(api, evidence, "failure.png")
                    (evidence / "failure-state.json").write_text(
                        json.dumps(api.call("ui.inspect"), indent=2), encoding="utf-8")
                except (Refused, EOFError, OSError):
                    pass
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
    assert hashlib.sha256(archive.read_bytes()).hexdigest() == sha
    report("gui_pass", zip_sha256=sha, evidence=str(evidence))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--evidence", type=Path, help="Directory for screenshots and host output.")
    args = parser.parse_args()
    evidence = args.evidence or Path(tempfile.mkdtemp(prefix="gearlab-seat-evidence-"))
    evidence.mkdir(parents=True, exist_ok=True)
    evidence = evidence.resolve()
    report("gui_evidence", path=str(evidence))
    with tempfile.TemporaryDirectory(prefix="seat-gui-", dir="/tmp") as tmp:
        run(args.archive.resolve(strict=True), Path(tmp), evidence)
