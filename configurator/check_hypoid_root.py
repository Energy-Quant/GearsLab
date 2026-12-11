"""Measure the circumferential return of either gap wall on a reopened hypoid.

At both trimmed ends, follow the native edges from the floor to the first
unchanged flank sample. In the developed end section the tooth should widen
toward its base. A wall that folds back under the tooth is a local reversal.
The reported distance is arc length at the floor radius, not cut depth.
"""

import argparse
from collections import defaultdict
import json
import math
import os
from pathlib import Path
import re
import tempfile
import zipfile

from check_host import isolated_env
from check_mate import run, step
from check_sectional_ends import screw_offsets


def measure(model):
    with zipfile.ZipFile(model) as saved:
        doc = json.loads(saved.read("document.json"))
        storage = json.loads(saved.read("plugins/gearlab-configurator/data.json"))
    report = storage.get("document", storage)
    p = report["input"]
    assert p["bevel_style"] == "hypoid"
    n, teeth = p["teeth"]
    sigma = math.radians(p["shaft_angle_deg"])
    delta = sigma - math.atan2(math.sin(sigma), teeth/n + math.cos(sigma))
    re_outer = teeth * p["outer_module_mm"] / (2 * math.sin(delta))
    screw = screw_offsets(p, "hypoid")[0][1]
    matrix, = [o["transform"] for o in doc["occurrences"] if o["name"] == "Wheel:1"]
    ids = {f["name"]: f["id"] for f in doc["features"]}
    loft, trim, pattern = [ids["Wheel " + name] for name in
                           ("indexed tooth sections", "sectional face limits", "teeth")]
    section, = [f for f in doc["features"] if f["name"] == "Wheel tooth sector section 01"]
    lines = len(section["sketch"]["curves"])
    sampled = report["wheel_generation"]["root_extension"] == "sampled_rounded_hob_limit"
    # Three of the original 12 depth intervals lie below the unchanged flank.
    assert lines % 2 == 0 and lines >= 30, lines
    band = 3+(lines-30)//2 if sampled else 3
    with tempfile.TemporaryDirectory(prefix="gearlab-hypoid-root-") as tmp:
        scratch = Path(tmp)
        previous_env = os.environ.copy()
        try:
            os.environ.update(isolated_env(scratch))
            solid, faces = run(scratch, "end-edges", [step("inspect.measure", bodies=["Wheel"]),
                                step("model.edges", body="Wheel")], "--in", model)
        finally:
            os.environ.clear()
            os.environ.update(previous_env)
    wheel, = solid["bodies"]
    assert wheel["closed"] and wheel["kernel"]["shells"] == 1 and wheel["volume_mm3"] > 0
    label = re.compile(rf"F{loft}:side:l(\d+)(?:@F{pattern}\.(\d+))?\|F{trim}:side:l(2|15)(?:~\d+)?")
    cut_edges = defaultdict(list)
    for e in faces["edges"]:
        match = label.fullmatch(e["name"])
        if match:
            line, sector, end = match.groups()
            cut_edges[end, int(sector or 0), int(line)].append(e)
    result = {"model": model.name, "input": p, "method": report["wheel_generation"]["root_extension"],
              "wheel_closed": True, "ends": {}}
    for end, end_id, u in [("toe", "2", re_outer - p["face_width_mm"]), ("heel", "15", re_outer)]:
        z0 = u * math.cos(delta)
        rho = math.hypot(u * math.sin(delta), screw)
        slope = z0 * math.tan(delta)**2 / rho
        norm = math.hypot(1, slope)

        def local(v):
            d = [v[i]-matrix[3][i] for i in range(3)]
            x, y, z = [sum(a*b for a, b in zip(row, d)) for row in matrix[:3]]
            r = math.hypot(x, y)
            assert abs(((r-rho)*slope + z-z0)/norm) < 0.003
            return math.atan2(y, x), (r-rho)*norm

        worst = [0., 0.]
        # Trim can merge upper flank faces. Those faces are optional for the
        # illustration, never for either wall of the measured root band.
        example = next(((k + teeth//3) % teeth for k in range(teeth)
                        if all(len(cut_edges[end_id, (k + teeth//3) % teeth, i]) == 1
                               for i in range(2, lines))), None)
        contour, angle_ref = [], None
        for sector in range(teeth):
            def strip(line):
                edges = cut_edges[end_id, sector, line]
                assert edges, (end, sector, line)
                return [local(e[k]) for e in edges for k in ("start", "mid", "end")]

            for side, (indices, sign) in enumerate((
                (range(3, 3+band), 1), (range(lines-2, lines-2-band, -1), -1)
            )):
                points = sorted((v for i in indices for v in strip(i)), key=lambda v: v[1])
                a0, h0 = points[0]
                r0 = rho + h0/norm
                prefix_max = 0.
                for a, h in points:
                    opening = sign * r0 * math.remainder(a-a0, math.tau)
                    worst[side] = max(worst[side], prefix_max - opening)
                    prefix_max = max(prefix_max, opening)
            if sector == example:
                # Stable angular datum on the unchanged tooth tip for before/after overlays.
                ta, tb = strip(lines//2), strip(lines//2+1)
                tip_joint = [v for v in ta if any(math.dist(v,w)<1e-6 for w in tb)]
                assert len(tip_joint) == 1
                angle_ref = tip_joint[0][0]
                contour = []
                for i in range(2, lines):
                    e, = cut_edges[end_id, sector, i]
                    v = [local(e[k]) for k in ("end", "mid", "start")]
                    v = [(rho*math.remainder(a-angle_ref, math.tau), h) for a,h in v]
                    if contour and math.dist(v[0], contour[-1]) > 1e-4:
                        v.reverse()
                    assert not contour or math.dist(v[0], contour[-1]) < 1e-4
                    contour.extend(v if not contour else v[1:])
        result["ends"][end] = {"teeth": teeth, "example_sector": example, "max_return_mm": max(worst),
                               "returns_by_side_mm": worst, "tip_datum_rad": angle_ref,
                               "pitch_radius_mm": rho, "profile_mm": contour}
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    result = measure(args.model.resolve(strict=True))
    args.output.write_text(json.dumps(result, indent=2) + "\n")
    for end, row in result["ends"].items():
        print(f"{end}: {row['teeth']} teeth, maximum wall return {row['max_return_mm']:.6f} mm")
    if max(row["max_return_mm"] for row in result["ends"].values()) > 0.005:
        raise SystemExit("reentrant hypoid gap wall")
