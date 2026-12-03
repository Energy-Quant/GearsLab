"""Check the finite rack, drive sign, limits, build modes and persistent study in SolidCraft."""
import json
import math
import os
import sys
import tempfile
from pathlib import Path

from check_attached_families import check as check_attached
from check_epicyclic import close, install, require_interference
from check_layout import fingerprints
from check_mate import run, step


DRIVER, SLIDER = "Pinion shaft", "Rack slide"
RADIUS, PITCH = 20.0, 2.0 * math.pi
PARAMS = {"backlash_mm": 0.12, "bore_mm": 6, "rack_back_mm": 0}


def inspect_saved(scratch, path):
    rack, pinion, joints, studies = run(scratch, "shape", [
        step("model.edges", body="Rack"), step("model.edges", body="Pinion"),
        step("joint.list"), step("motion.list")], "--in", path)
    assert not studies["studies"]
    tips = []
    coords = [pt for edge in rack["edges"] for pt in (edge["start"], edge["end"])]
    for edge in rack["edges"]:
        a, b = edge["start"], edge["end"]
        if all(abs(p[1]+18) < 1e-7 and abs(p[2]) < 1e-7 for p in (a, b)):
            tips.append((a[0] + b[0]) / 2)
    assert len(tips) == 24
    for i, x in enumerate(sorted(tips)):
        close(x, (i - 11.5) * PITCH)
    close(min(p[1] for p in coords), -27.5)
    close(max(p[2] for p in coords), 10.0)
    radii = [math.hypot(p[0], p[1]) for e in pinion["edges"] for p in (e["start"], e["end"])
             if abs(p[2]) < 1e-7]
    close(min(radii), 3.)
    close(max(radii), 22.)
    assert not joints["errors"] and not joints["conflicts"]
    js = {j["name"]: j for j in joints["joints"]}
    assert set(js) == {DRIVER, SLIDER}
    assert js[DRIVER]["type"] == "revolute" and js[SLIDER]["type"] == "slider"
    assert js[SLIDER]["frame_a"] == {"origin": [0.0, -RADIUS, 0.0], "z": [1.0, 0.0, 0.0]}
    (link,) = joints["links"]
    assert link["coupling"] == {"radius": RADIUS, "type": "rack_pinion"}
    assert (link["a"], link["b"]) == (js[DRIVER]["id"], js[SLIDER]["id"])
    close(link["ratio"], math.radians(RADIUS))
    travel = 12*PITCH - math.sqrt(22**2 - 18**2) - PITCH/2
    max_deg = math.degrees(travel / RADIUS)
    for edge, sign in enumerate((-1, 1)):
        close(js[SLIDER]["values"][0]["limits"][edge], sign*travel, 3e-6)
        close(js[DRIVER]["values"][0]["limits"][edge], sign*max_deg)

    requests = [-max_deg-10, -90., 0., 4.5, 90., max_deg+10]
    commands = []
    for angle in requests:
        commands.extend([step("joint.drive", joint=DRIVER, value=angle), step("joint.list"),
                         step("component.list"), step("inspect.interference", budget_s=30)])
    rows = run(scratch, "drive", commands, "--in", path)
    checked = []
    for i, requested in enumerate(requests):
        angle = min(max_deg, max(-max_deg, requested))
        drive, js, tree, interference = rows[4*i:4*i+4]
        assert not drive["conflicts"] and not drive["errors"]
        assert bool(drive.get("held")) == (angle != requested)
        values = {j["name"]: j["values"][0]["value"] for j in js["joints"]}
        spin, slide = values[DRIVER], values[SLIDER]
        close(spin, angle)
        close(slide, RADIUS * math.radians(angle))
        poses = {c["name"]: c["occurrences"][0]["transform"] for c in tree["components"] if c["id"]}
        assert math.dist(poses["Rack"][3][:3], [slide, 0, 0]) < 1e-7
        close(math.atan2(poses["Pinion"][0][1], poses["Pinion"][0][0]), math.radians(angle))
        require_interference(interference, f"rack {angle:g} deg")
        checked.append([spin, slide])
    return checked


def check(archive, scratch):
    plugin, approval = install(archive, scratch)
    base = {"path": str(plugin), "approval": approval}
    prints = []
    for label in ("preview", "parts", "legacy"):
        params = {**PARAMS, **({"build_mode": "parts"} if label == "parts" else {})}
        path = scratch / f"{label}.sc"
        result, measured, joints, studies, store = run(scratch, label, [
            step("plugin.run", **base, entry="rack-pinion", preview=label == "preview", params=params),
            step("inspect.measure"), step("joint.list"), step("motion.list"),
            step("storage.get", plugin=plugin.name)], "--save", path)
        report = result["result"]
        assert (not studies["studies"]) and "motion_study" not in report and "study" not in report
        assert len(joints["joints"]) == (2 if label == "legacy" else 0)
        assert len(joints["links"]) == (1 if label == "legacy" else 0)
        assert {b["name"] for b in measured["bodies"]} == {"Pinion", "Rack"}
        assert all(b["closed"] and b["kernel"]["shells"] == 1 and b["volume_mm3"] > 0
                   for b in measured["bodies"])
        if label == "preview":
            assert report["preview_kind"] == "exact_brep" and store["document"] is None
        else:
            assert report["geometry_generated"] and report.get("build_mode") == params.get("build_mode")
            assert store["document"] == {k: v for k, v in report.items() if k != "preview"}
        prints.append(fingerprints(path))
    assert prints[0] == prints[1] == prints[2], "native B-reps, features or placements differ"
    return {"brep_sha256": prints[0]["brep_sha256"], "angle_deg_and_travel_mm": inspect_saved(scratch, path),
            "attached_study": check_attached(archive, "rack-pinion")}


if __name__ == "__main__":
    archive = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-rack-") as tmp:
        scratch = Path(tmp)
        os.environ.update(HOME=tmp, XDG_RUNTIME_DIR=tmp, SOLIDCRAFT_SETTINGS_DIR=str(scratch/"settings"))
        for key in ("DATA", "STATE", "CACHE", "CONFIG"):
            os.environ[f"XDG_{key}_HOME"] = str(scratch / key.lower())
        print(json.dumps(check(archive, scratch)))
