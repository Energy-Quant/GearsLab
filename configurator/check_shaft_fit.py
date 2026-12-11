#!/usr/bin/env python3
"""Check an immutable GearLab ZIP with the real SolidCraft CLI and shaft faces."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess
import tempfile

from check_host import isolated_env


# Different radial hit directions, radius and Z station expose a point-distance bug.
SHAFTS = (
    ("Pinion datum", (0, 0, 0), 5, 16, (3, -4, 6)),
    ("Wheel datum", (50, 0, 4), 8, 18, (50, -8, 13)),
)
EXPECTED_CENTER = 50
EXPECTED_TEETH = (34, 66)
TARGET_RATIO = 1.94
FIT = {"layout": "shafts", "series": "iso", "target_ratio": TARGET_RATIO}
MANUAL = {**FIT, "layout": "center", "center_mm": EXPECTED_CENTER, "standard_module": "2"}
GEARS = {"Pinion", "Wheel"}
EVIDENCE = Path(__file__).resolve().parents[1] / "artifacts" / "shafts-first-dev3"


def report(stage, **details):
    print(json.dumps({"stage": stage, **details}, ensure_ascii=False), flush=True)


def environment(root):
    env = isolated_env(root)
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "SOLIDCRAFT_CONTROL_TOKEN", "SOLIDCRAFT_PLUGINS_DIR"):
        env.pop(name, None)
    env["TMPDIR"] = str(root)
    return env


def cli(env, *args):
    reply = subprocess.run(["solidcraft-cli", *map(str, args)], env=env,
                           capture_output=True, text=True, timeout=90)
    assert reply.returncode == 0, (args, reply.stderr)
    return json.loads(reply.stdout)


def package_info(archive, env):
    package = cli(env, "plugin", "check", archive, "--json")
    assert package["ok"] is True and not package["problems"], package
    for entry in ("spur", "en-spur"):
        spec, = [item for item in package["entries"] if item["name"] == entry]
        assert spec["input_schema"]["properties"]["ratio_tolerance_pct"]["default"] == 0.1
    sha = hashlib.sha256(archive.read_bytes()).hexdigest()
    report("archive", path=str(archive), plugin=package["version"], sha256=sha,
           cli=subprocess.check_output(["solidcraft-cli", "--version"], env=env, text=True).strip())
    return package, sha


@contextmanager
def session(env, root, archive, plugins):
    with (root / "cli.stderr").open("w+") as log:
        process = subprocess.Popen(
            ["solidcraft-cli", "--plugins-dir", str(plugins), "--keep-plugin-approvals",
             "mcp", "--headless", "--structured", "--allow-path", str(root),
             "--allow-path", str(archive.parent)],
            env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True,
        )
        serial = 0

        def send(message):
            process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
            process.stdin.flush()

        def rpc(method, params):
            nonlocal serial
            serial += 1
            send({"id": serial, "method": method, "params": params})
            for line in process.stdout:
                response = json.loads(line)
                if response.get("id") == serial:
                    assert "error" not in response, response
                    return response["result"]
            log.seek(0)
            raise RuntimeError(f"CLI ended before replying to {method}: {log.read()}")

        def execute(command, *, raw=False, **params):
            reply = rpc("tools/call", {"name": "execute", "arguments": {
                "command": command, "params": params, "verbose": False,
            }})
            if raw:
                return reply
            assert not reply.get("isError"), (command, reply)
            return reply["structuredContent"]["result"]

        try:
            rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {},
                               "clientInfo": {"name": "gearlab-shaft-fit-check", "version": "1"}})
            send({"method": "notifications/initialized"})
            yield execute
        finally:
            process.stdin.close()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait(timeout=10)
            process.stdout.close()


def close(actual, expected, tolerance=1e-6):
    assert math.isclose(actual, expected, rel_tol=0, abs_tol=tolerance), (actual, expected)


def cylinder_params():
    return [{"body_name": name, "base": base, "axis": (0, 0, 1),
             "radius": radius, "height": height, "operation": "new"}
            for name, base, radius, height, _ in SHAFTS]


def fixture_geometry(cmd):
    names = [name for name, *_ in SHAFTS]
    dimensions = {body["name"]: body for body in cmd("inspect.measure", bodies=names)["bodies"]}
    geometry = {}
    for name, base, radius, height, _ in SHAFTS:
        faces = cmd("model.faces", body=name)["faces"]
        wall, = [face for face in faces if face["surface_type"] == "cylinder"]
        assert wall["exact"] is True and wall["name"].endswith(":side"), wall
        cylinder = wall["cylinder"]
        for actual, expected in zip(cylinder["origin"][:2], base[:2]):
            close(actual, expected)
        close(abs(cylinder["axis"][2]), 1)
        close(cylinder["radius"], radius)
        body = dimensions[name]
        assert body["closed"] is True
        close(body["volume_mm3"], math.pi * radius ** 2 * height)
        geometry[name] = (faces, body)
    first, second = [next(f["cylinder"]["origin"] for f in faces if f["surface_type"] == "cylinder")
                     for faces, _ in geometry.values()]
    close(math.dist(first[:2], second[:2]), EXPECTED_CENTER)
    assert first[2] != second[2], (first, second)
    return geometry


def body_names(cmd):
    return {body["name"] for body in cmd("inspect.measure")["bodies"]}


def unchanged_state(cmd, plugin_id):
    return (cmd("document.revision"), body_names(cmd), cmd("joint.list"),
            cmd("storage.get", plugin=plugin_id)["document"])


def verify_fit(result):
    actual = (result["pinion"]["teeth"], result["wheel"]["teeth"])
    assert all(type(count) is int for count in actual) and actual == EXPECTED_TEETH, result
    assert result["build_mode"] == "attached" and result["module_source"] == "iso", result
    close(result["center_mm"], EXPECTED_CENTER)
    close(result["module_mm"], 1)
    close(result["ratio"], 66 / 34)
    for name, teeth in zip(("pinion", "wheel"), EXPECTED_TEETH):
        close(result[name]["pitch_diameter_mm"], teeth)


def verify_bodies(cmd, fixture):
    measured = {body["name"]: body for body in cmd("inspect.measure")["bodies"]}
    assert set(measured) == set(fixture) | GEARS, measured.keys()
    for name in GEARS:
        assert measured[name]["closed"] is True and measured[name]["volume_mm3"] > 0, measured[name]
    if fixture:
        assert fixture_geometry(cmd) == fixture


def verify_mounts(cmd, fixture):
    details = cmd("joint.inspect")["joints"]
    by_name = {joint["name"]: joint for joint in details}
    current = cmd("joint.list")
    assert not current["errors"] and not current["conflicts"], current
    native = {joint["name"]: joint for joint in current["joints"]}
    mounts = []
    for i, (name, base, *_rest) in enumerate(SHAFTS, 1):
        stable = next(face["name"] for face in fixture[name][0] if face["surface_type"] == "cylinder")
        joint_name = f"GearLab mount {i}"
        side = by_name[joint_name]["a"]
        assert side["occurrence"] == 0 and side["resolves"] is True, side
        snap = side["snap"]
        assert snap["face"] == stable, snap
        shaft = native[("Pinion shaft", "Wheel shaft")[i - 1]]["frame_a"]
        for actual, expected in zip(shaft["origin"][:2], base[:2]):
            close(actual, expected)
        close(abs(shaft["z"][2]), 1)
        mounts.append(stable)
    link, = current["links"]
    assert link["coupling"]["type"] == "gear", link
    close(link["ratio"], -34 / 66)
    return mounts


ISSUES = {
    "plane": (r"cylind", r"цилиндр"),
    "duplicate": (r"twice|duplicate|distinct", r"дважды|повтор|разные"),
    "stale": (r"document changed", r"документ изменился"),
    "zero": (r"toleran|exact ratio", r"допуск|точн"),
    "manual": (r"undercut", r"подрез"),
    "fixed_center": (r"measured shaft distance", r"измеренн\w+ между валами"),
}


def check_language(cmd, root, package, sha, archive, plugins, lang):
    plugin_id = package["id"]
    cmd("plugin.install", path=str(archive), approval=package["approval"], archive=sha)

    def invoke(entry, params, *, preview=False, raw=False):
        reply = cmd("plugin.run", path=str(plugins / plugin_id), approval=package["approval"],
                    entry=entry, params=params, preview=preview, raw=raw)
        return reply if raw else reply["result"]

    assert invoke("gearlab-settings", {"language": lang})["effective_language"] == lang
    entry = "en-spur" if lang == "en" else "spur"
    for params in cylinder_params():
        cmd("solid.cylinder", **params)
    fixture = fixture_geometry(cmd)
    assert cmd("component.list")["active"] == 0
    close(math.dist(SHAFTS[0][-1], SHAFTS[1][-1]), math.sqrt(2274))
    fixture_path = str(root / "fixture.sc")
    cmd("file.save", path=fixture_path)
    fixture_sha = hashlib.sha256(Path(fixture_path).read_bytes()).digest()

    def pick_for(name, point, surface):
        faces = fixture[name][0]
        face = next(face for face in faces if face["surface_type"] == surface)
        return {"type": "face", "body": name, "index": face["index"], "point": point}

    picks = [pick_for(name, point, "cylinder") for name, _, _, _, point in SHAFTS]
    name, base, *_ = SHAFTS[1]
    cap, = [face for face in fixture[name][0] if face["name"].endswith(":bottom")]
    wrong = {"type": "face", "body": name, "index": cap["index"], "point": base}

    def capture(selection):
        cmd("select.set", items=selection)
        token = invoke("capture-datums", {})
        snapshot = json.loads(token["attachment_binding"])
        assert [(p["body"], p["index"]) for p in snapshot["picks"]] == [
            (p["body"], p["index"]) for p in selection], snapshot
        assert snapshot["token"] == json.loads(token["attachment_revision"])
        assert token["build_mode"] == "attached"
        return token

    def reject(label, params):
        before = unchanged_state(cmd, plugin_id)
        for dry_run in (True, False):
            reply = invoke(entry, params, preview=dry_run, raw=True)
            assert reply.get("isError"), (label, dry_run, reply)
            structured = reply["structuredContent"]
            error = structured.get("plugin_error") or structured["result"]
            message = json.dumps(error, ensure_ascii=False).lower()
            assert re.search(ISSUES[label][lang == "ru"], message), (label, lang, error)
            if label == "manual":
                assert re.search(r"\b17\D{1,20}33\b", message), error
                recovery = (r"auto module|smaller module|reduce the module",
                            r"автомодуль|меньший модуль|уменьшить модуль")
                assert re.search(recovery[lang == "ru"], message), error
            assert unchanged_state(cmd, plugin_id) == before, (label, dry_run)
            report("reject", language=lang, case=label, cli_dry_run=dry_run, error=error)

    original = capture(picks)
    report("fixture", language=lang, selection=json.loads(original["attachment_binding"])["picks"],
           sidewalls=[next(face["cylinder"] for face in faces if face["surface_type"] == "cylinder")
                      for faces, _ in fixture.values()], center_mm=50)
    # Check the public request without any center, module or tolerance defaults filled in.
    preview = invoke(entry, {**original, **FIT}, preview=True)
    verify_fit(preview)
    assert preview["preview"] is True and preview["preview_kind"] == "exact_brep", preview
    assert preview["preview_geometry"] is True and cmd("joint.list")["joints"] == [], preview
    verify_bodies(cmd, fixture)
    report("cli_dry_run", language=lang, center_mm=preview["center_mm"],
           module_mm=preview["module_mm"], teeth=EXPECTED_TEETH, ratio=preview["ratio"])

    # The CLI plug-in dry run can leave exact solids in memory. Reopen the pristine input.
    assert hashlib.sha256(Path(fixture_path).read_bytes()).digest() == fixture_sha
    cmd("doc.open", path=fixture_path)
    assert body_names(cmd) == set(fixture)
    fixture = fixture_geometry(cmd)
    reject("plane", {**capture([picks[0], wrong]), **FIT})
    token = capture(picks)
    # Exercise the manual-pick path with a real stable face and live captured token.
    duplicate = {**token, "attachment_picks": [picks[0], dict(picks[0], point=[0, -5, 7])]}
    reject("duplicate", {**duplicate, **FIT})
    reject("zero", {**token, **FIT, "ratio_tolerance_pct": 0})
    reject("fixed_center", {**token, **MANUAL, "center_mm": 51})
    reject("manual", {**token, **MANUAL})
    manual_preview = invoke(entry, {**token, **MANUAL, "standard_module": "1"}, preview=True)
    verify_fit(manual_preview)
    assert manual_preview["preview"] is True
    report("manual_recovery_cli_dry_run", language=lang, module_mm=manual_preview["module_mm"])
    cmd("doc.open", path=fixture_path)
    token = capture(picks)

    # Change the document with a separate authored edit, then prove stale rejection is atomic.
    before_edit = cmd("document.revision")
    cmd("solid.cylinder", body_name="Revision probe", base=[120, 0, 0], radius=2, height=2)
    assert cmd("document.revision")["revision"] != before_edit["revision"]
    reject("stale", {**token, **FIT})
    cmd("doc.open", path=fixture_path)
    assert body_names(cmd) == set(fixture)
    token = capture(picks)
    reject("manual", {**token, **MANUAL})
    # Recover by switching the layout back to shafts using the very same opaque pick snapshot.
    applied = invoke(entry, {**token, **FIT})
    verify_fit(applied)
    assert applied["preview"] is False
    verify_bodies(cmd, fixture)
    saved = str(root / "attached.sc")
    cmd("file.save", path=saved)
    cmd("doc.open", path=saved)
    verify_bodies(cmd, fixture)
    stored = cmd("storage.get", plugin=plugin_id)["document"]
    verify_fit(stored)
    mounts = verify_mounts(cmd, fixture)

    study_id = applied["motion_study"]["study"]
    study, = cmd("motion.list")["studies"]
    assert study["id"] == study_id == stored["motion_study"]["study"]
    motion = cmd("motion.play", study=study_id, step=30)
    assert motion["moved"] and not motion.get("unmoved"), motion
    native = cmd("joint.list")
    assert not native["errors"] and not native["conflicts"], native
    values = {j["name"]: j["values"][0]["value"] for j in native["joints"] if j["values"]}
    close(values["Pinion shaft"], 90)
    close(values["Wheel shaft"] / values["Pinion shaft"], -34 / 66)
    assert fixture_geometry(cmd) == fixture
    report("apply_save_reopen_motion", language=lang, center_mm=applied["center_mm"],
           module_mm=applied["module_mm"], teeth=EXPECTED_TEETH, ratio=applied["ratio"],
           new_closed_solids=2, mounts=mounts, driver_deg=values["Pinion shaft"],
           follower_deg=values["Wheel shaft"])

    cmd("file.new", name="Explicit teeth parts")
    parts = invoke(entry, {"layout": "teeth", "build_mode": "parts",
                           "pinion_teeth": 24, "wheel_teeth": 48, "standard_module": "2"})
    assert parts["build_mode"] == "parts" and parts["preview"] is False, parts
    assert (parts["pinion"]["teeth"], parts["wheel"]["teeth"]) == (24, 48), parts
    close(parts["center_mm"], 72)
    close(parts["module_mm"], 2)
    verify_bodies(cmd, {})
    assert cmd("joint.list")["joints"] == []
    report("explicit_teeth_parts", language=lang, center_mm=72, teeth=[24, 48])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    archive = parser.parse_args().archive.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-shaft-fit-") as directory:
        root = Path(directory)
        package, sha = package_info(archive, environment(root))
        for lang in ("en", "ru"):
            scratch = root / lang
            scratch.mkdir(mode=0o700)
            env = environment(scratch)
            plugins = scratch / "plugins"
            with session(env, scratch, archive, plugins) as cmd:
                check_language(cmd, scratch, package, sha, archive, plugins, lang)
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == sha
    report("pass", zip_sha256=sha)


if __name__ == "__main__":
    main()
