#!/usr/bin/env python3
"""Verify attached shaft-first Preview and Apply in an isolated Linux window."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import tempfile

from check_motion_companion import manual_click, until
from check_shaft_fit import (
    EVIDENCE, SHAFTS, TARGET_RATIO, cli, cylinder_params, environment, fixture_geometry,
    package_info, report, unchanged_state, verify_bodies, verify_fit, verify_mounts,
)
from gearlab_motion import Refused, connect


MEASURED = re.compile(r"Measured shaft centre\.?\s+distance 50[.,]000 mm", re.I)


def stable_handle(api, key):
    name = f"plugin_dialog:{key}"
    last = None
    samples = 0

    def position():
        nonlocal last, samples
        handles = [h for h in api.call("ui.handles", {"prefix": name}) if h["name"] == name]
        point = (handles[0]["x"], handles[0]["y"]) if len(handles) == 1 else None
        samples = samples + 1 if point == last else 1
        last = point
        return point if samples >= 4 else None

    return until(position)


def screenshot(api, directory, name):
    path = directory / name
    api.call("ui.screenshot", {"path": str(path)})
    assert path.is_file() and path.stat().st_size > 0, path
    return path


def scroll_form(api, delta):
    x, footer = stable_handle(api, "run")
    api.call("ui.scroll", {"x": x, "y": footer - 90, "delta": delta})


def set_ratio(api, env, root):
    scroll_form(api, -175)
    manual_click(env, root, *stable_handle(api, "field:target_ratio"))
    # Keyboard events go through this window's private control socket.
    api.call("ui.key", {"key": "A", "ctrl": True})
    api.call("ui.text", {"text": str(TARGET_RATIO)})
    api.call("ui.key", {"key": "Enter"})
    scroll_form(api, 650)


def ocr(path, env, *, tsv=False):
    args = ["tesseract", str(path), "stdout", "--psm", "11"]
    if tsv:
        args.append("tsv")
    return subprocess.run(args, env=env, text=True, capture_output=True,
                          check=True, timeout=15).stdout


def enable_preview(api, env, root, evidence):
    scroll_form(api, -5000)
    footer_x, footer_y = stable_handle(api, "run")

    def preview_row():
        shot = screenshot(api, evidence, "03-preview-control.png")
        for line in ocr(shot, env, tsv=True).splitlines():
            columns = line.split("\t")
            if len(columns) != 12 or columns[-1] != "Preview":
                continue
            left, top, _, height = map(int, columns[6:10])
            if footer_x - 240 < left < footer_x and footer_y - 350 < top < footer_y - 18:
                return top + height / 2
        return None

    # Preview is the native form checkbox at the right of its OCR-verified label.
    manual_click(env, root, footer_x + 29, until(preview_row))
    scroll_form(api, 5000)


def pick_sidewalls(api, env, root, fixture):
    clicks = []
    manual_click(env, root, *stable_handle(api, "field:attachment_picks"))

    def picked():
        dialog = api.call("ui.selection")["dialog"] or []
        return [item for field in dialog for item in field["items"]]

    def project_sidewall(name, radius, height, base):
        wall, = [f for f in fixture[name][0] if f["surface_type"] == "cylinder"]
        radial_x = 0.3 * radius if not clicks else -0.25 * radius
        point = [base[0] + radial_x, base[1] - math.sqrt(radius ** 2 - radial_x ** 2),
                 base[2] + height * 0.5]
        screen, = api.call("ui.worldToScreen", {"points": [point]})
        assert screen is not None, (point, api.call("ui.inspect")["viewport"])
        pixel = [round(value) for value in screen]
        hit, = api.call("ui.pick", {"frame": "window", "pixels": [pixel]})["hits"]
        assert hit and (hit["body"], hit["face"]) == (name, wall["index"]), (pixel, hit, wall)
        assert not hit.get("edge") and not hit.get("vertex"), hit
        return pixel, hit

    for name, base, radius, height, _ in SHAFTS:
        pixel, hit = project_sidewall(name, radius, height, base)
        manual_click(env, root, *pixel)
        clicks.append({"body": name, "index": hit["face"], "world": hit["point"], "pixel": pixel})
        items = until(picked, lambda rows: len(rows) == len(clicks))
        assert [(p["body"], p["index"]) for p in items] == [
            (p["body"], p["index"]) for p in clicks], items
        report("gui_pointer_pick", **clicks[-1], ordered_count=len(items))
    return clicks


def exercise(api, env, root, evidence, plugin_id, design):
    def cmd(command, **params):
        return api.engine(command, params)

    until(lambda: cmd("document.list")["documents"],
          lambda docs: any(d["active"] and d["path"] == str(design) for d in docs))
    until(lambda: api.call("ui.inspect")["viewport"])
    api.call("ui.prefs", {"language": "en"})
    fixture = fixture_geometry(cmd)
    revision = unchanged_state(cmd, plugin_id)
    api.call("ui.view", {"view": "front"})
    api.call("ui.start", {"command": "plugin.edit", "params": {
        "plugin": plugin_id, "entry": "new-cylindrical", "params": {"build_mode": "attached"},
    }})
    manual_click(env, root, *stable_handle(api, "run"))
    stable_handle(api, "field:attachment_picks")
    screenshot(api, evidence, "01-attached-launcher.png")
    api.call("ui.camera", {"target": [30, 0, 12], "distance": 108})
    clicks = pick_sidewalls(api, env, root, fixture)
    screenshot(api, evidence, "02-sidewalls-picked.png")

    # The launcher must select shaft mode itself, and the form must expose its ratio.
    # Headless execution separately tests omitted tolerance/module and the manual recovery.
    assert not api.call("ui.handles", {"prefix": "plugin_dialog:field:center_mm"})
    try:
        set_ratio(api, env, root)
    except AssertionError as error:
        raise AssertionError("Attached launcher did not expose the default shaft-fit ratio") from error

    enable_preview(api, env, root, evidence)

    state = until(lambda: api.call("ui.inspect")["preview"],
                  lambda p: p["active"] and not p["busy"] and not p["error"], seconds=30)

    api.call("ui.view", {"view": "top"})
    api.call("ui.camera", {"target": [35, 0, 9], "distance": 155})
    api.call("ui.move", {"x": 756, "y": 206})

    def fit_text():
        shot = screenshot(api, evidence, "04-ephemeral-preview.png")
        result = ocr(shot, env)
        (evidence / "04-ephemeral-preview.txt").write_text(result, encoding="utf-8")
        return result if MEASURED.search(result) else None

    fit = until(fit_text)
    assert unchanged_state(cmd, plugin_id) == revision
    report("gui_ephemeral_preview", text=MEASURED.search(fit).group(), preview_state=state)

    manual_click(env, root, *stable_handle(api, "run"))

    def applied():
        data = cmd("storage.get", plugin=plugin_id)["document"]
        return data if isinstance(data, dict) and data.get("build_mode") == "attached" else None

    result = until(applied, seconds=90)
    verify_fit(result)
    verify_bodies(cmd, fixture)
    assert cmd("document.revision") != revision[0]
    mounts = verify_mounts(cmd, fixture)
    screenshot(api, evidence, "05-applied.png")
    report("gui_apply", center_mm=result["center_mm"], module_mm=result["module_mm"],
           ratio=result["ratio"], mounts=mounts, picked_sidewalls=clicks,
           manual_recovery="headless check")


def run(archive, root, evidence):
    env = environment(root)
    # A short runtime path keeps private Wayland and wayvnc Unix sockets below sun_path limits.
    env.update(WLR_BACKENDS="headless", WLR_LIBINPUT_NO_DEVICES="1", WLR_HEADLESS_OUTPUTS="1")
    env.setdefault("SOLIDCRAFT_WINDOW_RUNNER", "eframe")
    env.setdefault("WLR_RENDERER", "gles2")
    package, sha = package_info(archive, env)
    report("desktop", version=subprocess.check_output(
        ["solidcraft", "--version"], env=env, text=True).strip(),
        runner=env["SOLIDCRAFT_WINDOW_RUNNER"], renderer=env["WLR_RENDERER"])
    cli(env, "--keep-plugin-approvals", "exec", "plugin.install",
        json.dumps({"path": str(archive), "approval": package["approval"], "archive": sha}))
    design = root / "shaft-fit.sc"
    commands = [{"command": "solid.cylinder", "params": params} for params in cylinder_params()]
    script = root / "fixture.json"
    script.write_text(json.dumps(commands), encoding="utf-8")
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
                try:
                    screenshot(api, evidence, "failure.png")
                    state = api.call("ui.inspect")
                    (evidence / "failure-state.json").write_text(
                        json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
                except (Refused, EOFError, OSError):
                    pass
            raise
        finally:
            if api:
                try:
                    api.call("app.quit", {"ask": False})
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    archive = parser.parse_args().archive.resolve(strict=True)
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    evidence = Path(tempfile.mkdtemp(prefix="gui-", dir=EVIDENCE))
    report("gui_evidence", path=str(evidence))
    with tempfile.TemporaryDirectory(prefix="shaft-gui-", dir="/tmp") as tmp:
        run(archive, Path(tmp), evidence)


if __name__ == "__main__":
    main()
