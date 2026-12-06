"""Verify planetary teeth on saved native solids, not the plugin's own calculations."""
import argparse
import cmath
import json
import math
import tempfile
from pathlib import Path

from check_epicyclic import PLANETS, close, install, require_bodies, require_interference
from check_layout import fingerprints
from check_mate import run, step


def verify_geometry(scratch, path, kind, width):
    zs, zp, zr = 25, 23, 71
    beta = 0.0 if kind == "spur" else math.radians(-20 if kind == "helical" else 20)
    module_t = 2.0 / math.cos(beta)
    orbit = (zs + zp) * module_t / 2.0
    names = ["Sun", "Ring", "Planet 1", "Planet 2", "Planet 3", "Carrier"]
    tree, measured, *models = run(scratch, "reopen", [
        step("component.list", compact=True, bodies=True), step("inspect.measure"),
        *(step("model.edges", body=name) for name in names),
    ], "--in", path)
    _, bodies = require_bodies(tree, measured, PLANETS)
    assert all(b["kernel"]["shells"] == 1 for b in bodies.values())
    worst = 0.0
    for i, (name, model) in enumerate(zip(names[:-1], models[:-1])):
        is_planet = i >= 2
        z = zp if is_planet else (zs, zr)[i]
        pitch = z * module_t / 2.0
        tip = pitch + (-2.0 if name == "Ring" else 2.0)
        theta = math.tau * (i - 2) / 3.0 if is_planet else 0.0
        x, y = (orbit * math.cos(theta), orbit * math.sin(theta)) if is_planet else (0., 0.)
        base = ((1 + zs / zp) * theta + math.pi - math.pi / zp if is_planet
                else (0.0, math.pi / zr)[i])
        slope = math.tan(beta) / pitch * (1 if name == "Sun" else -1)
        heights = (0., width / 2, width) if kind == "herringbone" else (0., width)
        close(bodies[name]["bbox"]["min"][2], 0.0, 1e-6)
        close(bodies[name]["bbox"]["max"][2], width, 1e-6)
        vertices = {tuple(round(v, 9) for v in e[k]) for e in model["edges"] for k in ("start", "end")}
        radii_at_base = [math.hypot(a-x, b-y) for a, b, h in vertices if abs(h) < 1e-7]
        if name == "Ring":
            close(min(radii_at_base), tip)
            close(max(radii_at_base), pitch + 2.0 * (1.25 + 3.0))
        elif is_planet:
            close(min(radii_at_base), 0.35 * pitch)
        for h in heights:
            angles = [math.atan2(b-y, a-x) for a, b, c in vertices
                      if abs(c-h) < 1e-7 and abs(math.hypot(a-x, b-y) - tip) < 1e-7]
            # Fourier phase of the tip vertices gives the tooth center, modulo one pitch.
            assert len(angles) >= z, (name, h, len(angles))
            moment = sum(cmath.exp(1j * z * a) for a in angles) / len(angles)
            assert abs(moment) > 0.5, (name, h, moment)
            travel = min(h, width-h) if kind == "herringbone" else h
            residual = math.remainder(cmath.phase(moment)/z - base - slope*travel, math.tau/z)
            worst = max(worst, abs(residual))
            close(residual, 0.0)
        for h0, h1 in zip(heights, heights[1:]):
            traces = []
            for e in model["edges"]:
                p, q = sorted((e["start"], e["end"]), key=lambda pt: pt[2])
                if abs(p[2]-h0) < 1e-7 and abs(q[2]-h1) < 1e-7:
                    if abs(math.hypot(p[0]-x, p[1]-y) - tip) < 1e-7:
                        traces.append(math.remainder(math.atan2(q[1]-y, q[0]-x)
                                                     - math.atan2(p[1]-y, p[0]-x), math.tau))
            assert len(traces) >= z, (name, h0, h1, len(traces))
            for turn in traces:
                close(turn, (h1-h0) * slope * (-1 if h0 > 0 else 1))

    carrier = [e[k] for e in models[-1]["edges"] for k in ("start", "end")]
    for i in range(3):
        a = i * math.tau / 3.0
        x, y = orbit * math.cos(a), orbit * math.sin(a)
        pin = 0.32 * zp * module_t / 2.0
        assert any(abs(h) < 1e-7 and abs(math.hypot(px-x, py-y)-pin) < 1e-7
                   for px, py, h in carrier)
    assert any(abs(h - (width + 0.5)) < 1e-7 for _, _, h in carrier), "plate has no 0.5 mm axial gap"

    steps = []
    for fraction in (0.0, 0.25, 0.5, 1.0):
        steps += [step("joint.drive", joint="Sun shaft", value=360/zs*fraction),
                  step("joint.list"), step("inspect.interference", budget_s=90)]
    rows = run(scratch, "drive", steps, "--in", path)
    checks = []
    for i, f in enumerate((0.0, 0.25, 0.5, 1.0)):
        drive, listed, interference = rows[3*i:3*i+3]
        assert not drive["errors"] and not drive["conflicts"]
        angles = {j["name"]: j["values"][0]["value"] for j in listed["joints"] if j["values"]}
        angle = 360/zs*f
        out = zs/(zs+zr)
        close(angles["Sun shaft"], angle)
        close(angles["Carrier shaft"], angle * out)
        for n in range(1, 4):
            close(angles[f"Planet {n} shaft"], -angle * (1-out) * zs/zp)
        checks.append(require_interference(interference, f"{angle:g} deg"))
    return {"bodies": len(bodies), "max_tip_phase_error_rad": worst, "poses": checks}


def check(archive, kind, scratch, width=8.0):
    plugin, approval = install(archive, scratch)
    params = {"sun_teeth": 25, "planet_teeth": 23, "face_width_mm": width}
    if kind != "spur":
        params.update(planetary_tooth_type=kind, pinion_hand="left" if kind == "helical" else "right")
    stamps = []
    for preview in (True, False):
        path = scratch / ("preview.sc" if preview else "assembly.sc")
        built, joints = run(scratch, f"build-{preview}", [
            step("plugin.run", entry="planetary-draft", preview=preview, params=params,
                 approval=approval, path=str(plugin)), step("joint.list")], "--save", path)
        assert built["result"]["preview"] == preview
        close(built["result"]["input"]["face_width_mm"], width)
        active = width / 2 if kind == "herringbone" else width
        beta = math.radians(0 if kind == "spur" else 20)
        close(built["result"]["overlap_per_mesh"], active * math.sin(beta) / (2 * math.pi))
        if preview:
            assert built["result"]["preview_kind"] == "exact_brep" and not joints["joints"]
        else:
            assert built["result"]["geometry_generated"] and len(joints["links"]) == 4
        stamps.append(fingerprints(path))
    a, b = stamps
    assert a["brep_sha256"] == b["brep_sha256"] and a["features_sha256"] == b["features_sha256"]
    assert a["poses"].keys() == b["poses"].keys()
    for name in a["poses"]:
        for row1, row2 in zip(a["poses"][name], b["poses"][name]):
            for v1, v2 in zip(row1, row2):
                close(v1, v2)
    return {"type": kind, "face_width_mm": width, "brep_sha256": b["brep_sha256"],
            **verify_geometry(scratch, path, kind, width)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--case", action="append", choices=("spur", "helical", "herringbone"))
    parser.add_argument("--width", type=float, default=8.0, help="total face width in mm")
    args = parser.parse_args()
    for case in args.case or ("spur", "helical", "herringbone"):
        with tempfile.TemporaryDirectory(prefix=f"gearlab-planetary-{case}-") as tmp:
            print(json.dumps(check(args.archive.resolve(), case, Path(tmp), args.width)), flush=True)
