"""Probe the original +8 mm wheel's thin heel on a reopened B-rep, not a mesh."""

import argparse
import json
import math
from pathlib import Path
import tempfile
import zipfile

from check_mate import run, step


# Native dev.3 wheel: midpoint of the tooth-space floor edge at the heel.
# Local cylindrical coordinates (radius, azimuth, axial position). No feature ID
# is used to relocate the witness; regenerating a blank can change the topology.
ROOT = (58.64720262755679, 0.09057090222497932, 33.367228538194624)
DIRECTION = (-0.4492397036406215, 0.8934112651365477)
TARGET = 9.004676603340792


def probe(model):
    with zipfile.ZipFile(model) as archive:
        report = json.loads(archive.read("plugins/gearlab-configurator/data.json"))
    inp = report.get("document", report)["input"]
    expected = {
        "axis_offset_mm": 8, "teeth": [20, 40], "outer_module_mm": 3, "face_width_mm": 20,
        "trace_angle_deg": 30, "trace_radius_mm": 80, "shaft_angle_deg": 90,
        "pressure_angle_deg": 20, "backlash_mm": 0.15,
    }
    for key, value in expected.items():
        if isinstance(value, list):
            assert inp[key] == value, (key, inp[key])
        else:
            assert math.isclose(inp[key], value, rel_tol=0, abs_tol=1e-8), (key, inp[key])
    assert inp["bevel_style"] == "hypoid", inp
    dr, dz = DIRECTION
    r0, angle, z0 = ROOT
    # Stay just off the free end face to measure material rather than follow
    # the end surface. Negative depths are controls in the original tooth gap.
    depths = [-0.1, -0.02, 0.02, 0.10, 0.13104, 0.13604, 0.2]
    depths += [i * 0.25 for i in range(1, 37)] + [TARGET]
    with tempfile.TemporaryDirectory(prefix="gearlab-heel-witness-") as tmp:
        scratch = Path(tmp)
        tree, = run(scratch, "get_pose", [step("component.list")], "--in", model)
        pose, = [o["transform"] for c in tree["components"] if c["name"] == "Wheel"
                 for o in c["occurrences"]]
        points = []
        for depth in depths:
            r = r0 + dr * depth - dz * 0.005
            z = z0 + dz * depth + dr * 0.005
            local = [r * math.cos(angle), r * math.sin(angle), z]
            points.append([pose[3][j] + sum(local[i] * pose[i][j] for i in range(3))
                           for j in range(3)])
        reply, = run(scratch, "classifications", [
            step("inspect.classify_points", body="Wheel", points=points),
        ], "--in", model)
    rows = {d: v["class"] for d, v in zip(depths, reply["results"], strict=True)}
    assert all(rows[d] == "outside" for d in depths if d < 0), ("tooth space filled", rows)
    assert rows[0.02] == "inside", ("cannot find original tooth floor", rows)
    return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("model", type=Path)
    parser.add_argument("--expect-dev3-film", action="store_true",
                        help="Require the original short failure bracket, not an arbitrary failure.")
    args = parser.parse_args()
    rows = probe(args.model.resolve(strict=True))
    if args.expect_dev3_film:
        assert rows[0.13104] == "inside" and rows[0.13604] == "outside", rows
        assert all(c == "outside" for t, c in rows.items() if t >= 0.13604), rows
    else:
        assert all(c == "inside" for t, c in rows.items() if t > 0), rows
    print(json.dumps({"model": str(args.model), "sampled_target_mm": TARGET,
                      "depth_mm_to_class": rows, "expected_old_film": args.expect_dev3_film}))
